using System;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    // WinRT parameterized IIDs for AsyncOperationCompletedHandler<IVectorView<Radio>>
    // and AsyncOperationCompletedHandler<RadioAccessStatus>. These delegates inherit IUnknown.
    [ComVisible(true), Guid("D30691E6-60A0-59C9-8965-5BBE282E8208"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IRadioListCompleted { [PreserveSig] int Invoke(IntPtr operation, int status); }

    [ComVisible(true), Guid("BD248E73-F05F-574C-AE3D-9B95C4BF282A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IRadioAccessCompleted { [PreserveSig] int Invoke(IntPtr operation, int status); }

    [ComVisible(true), ClassInterface(ClassInterfaceType.None)]
    public sealed class RadioCompletion : IRadioListCompleted, IRadioAccessCompleted
    {
        internal readonly TaskCompletionSource<int> Completion = new TaskCompletionSource<int>(TaskCreationOptions.RunContinuationsAsynchronously);
        public int Invoke(IntPtr operation, int status)
        {
            if (status >= 1 && status <= 3) Completion.TrySetResult(status);
            return 0;
        }
    }

    // Windows.Devices.Radios ABI. Start consent on the UI STA; enumerate devices on an MTA.
    internal sealed class WindowsRadios : IDisposable
    {
        private const string ClassName = "Windows.Devices.Radios.Radio";
        private static readonly Guid StaticsId = new Guid("5FB6A12E-67CB-46AE-AAE9-65919F86EFF4");
        private static readonly Guid AsyncInfoId = new Guid("00000036-0000-0000-C000-000000000046");

        [DllImport("combase.dll")] private static extern int RoInitialize(int type);
        [DllImport("combase.dll")] private static extern void RoUninitialize();
        [DllImport("combase.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int WindowsCreateString(string value, int length, out IntPtr hstring);
        [DllImport("combase.dll")] private static extern int WindowsDeleteString(IntPtr hstring);
        [DllImport("combase.dll")] private static extern int RoGetActivationFactory(IntPtr name, ref Guid iid, out IntPtr factory);

        [DllImport("combase.dll")]
        private static extern IntPtr WindowsGetStringRawBuffer(IntPtr value, out int length);
        private delegate int GetByte(IntPtr self, out byte value);
        private delegate int GetObject(IntPtr self, out IntPtr value);
        private delegate int GetInt(IntPtr self, out int value);
        private delegate int IndexedObject(IntPtr self, int index, out IntPtr value);
        private delegate int PutHandler(IntPtr self, IntPtr handler);
        private delegate int Call(IntPtr self);

        // IInspectable has six vtable entries. The following slots are from windows.devices.radios.h,
        // windows.foundation.h (IAsyncOperation) and asyncinfo.h (IAsyncInfo).
        private static T Method<T>(IntPtr self, int slot) where T : class
        {
            IntPtr entry = Marshal.ReadIntPtr(Marshal.ReadIntPtr(self), slot * IntPtr.Size);
            return (T)(object)Marshal.GetDelegateForFunctionPointer(entry, typeof(T));
        }

        private static void Check(int hr) { Marshal.ThrowExceptionForHR(hr, new IntPtr(-1)); }
        private static void Release(IntPtr ptr) { if (ptr != IntPtr.Zero) Marshal.Release(ptr); }

        private static int Integer(IntPtr self, int slot)
        {
            int value;
            Check(Method<GetInt>(self, slot)(self, out value));
            return value;
        }

        private static IntPtr ObjectAt(IntPtr self, int slot)
        {
            IntPtr value;
            Check(Method<GetObject>(self, slot)(self, out value));
            return value;
        }

        private IntPtr _factory;
        private bool _initialized;

        private WindowsRadios() : this(ClassName, StaticsId) { }

        private WindowsRadios(string className, Guid iid)
        {
            Check(RoInitialize(Thread.CurrentThread.GetApartmentState() == ApartmentState.STA ? 0 : 1));
            _initialized = true;
            IntPtr name = IntPtr.Zero;
            try
            {
                Check(WindowsCreateString(className, className.Length, out name));
                Check(RoGetActivationFactory(name, ref iid, out _factory));
            }
            catch { Dispose(); throw; }
            finally { if (name != IntPtr.Zero) WindowsDeleteString(name); }
        }

        public void Dispose()
        {
            Release(_factory);
            _factory = IntPtr.Zero;
            if (_initialized) { RoUninitialize(); _initialized = false; }
        }

        // Transfer the owned operation to the completion continuation. Even an inline Invoke
        // cannot close it until put_Completed returns. A caller abandoning its wait owns no COM refs.
        private static Task<T> Track<T>(IntPtr operation, Type handlerType, Func<IntPtr, T> results)
        {
            IntPtr handler = IntPtr.Zero;
            Task<int> terminal;
            try
            {
                var callback = new RadioCompletion();
                handler = Marshal.GetComInterfaceForObject(callback, handlerType);
                Check(Method<PutHandler>(operation, 6)(operation, handler));
                terminal = callback.Completion.Task;
            }
            catch (Exception) { terminal = WaitForTerminalAsync(operation); }
            finally { Release(handler); }

            return FinishOnTerminal(terminal, () => results(operation), delegate
            {
                Guid iid = AsyncInfoId;
                IntPtr info;
                if (Marshal.QueryInterface(operation, ref iid, out info) < 0) return;
                // GetResults may already have transferred a list reference to the caller.
                // A failing Close HRESULT must not discard that owned return value.
                try { Method<Call>(info, 10)(info); }
                finally { Release(info); }
            }, () => Release(operation));
        }

        private static IntPtr AsyncInfo(IntPtr operation)
        {
            Guid iid = AsyncInfoId;
            IntPtr info;
            Check(Marshal.QueryInterface(operation, ref iid, out info));
            return info;
        }

        internal static Task<T> FinishOnTerminal<T>(Task<int> terminal, Func<T> results, Action close, Action release)
        {
            return terminal.ContinueWith(t =>
            {
                try
                {
                    t.GetAwaiter().GetResult();
                    try { return results(); }
                    finally { close(); }
                }
                finally { release(); }
            }, TaskScheduler.Default);
        }

        // A provider that rejects put_Completed still owns a running operation.
        private static async Task<int> WaitForTerminalAsync(IntPtr operation)
        {
            for (;;)
            {
                try
                {
                    IntPtr info = AsyncInfo(operation);
                    try
                    {
                        int status = Integer(info, 7);
                        if (status >= 1 && status <= 3) return status;
                    }
                    finally { Release(info); }
                }
                catch (Exception) { /* A failed observation is not a terminal status. */ }
                await Task.Delay(500).ConfigureAwait(false);
            }
        }

        internal static Task<int> RequestAccessAsync()
        {
            using (var context = new WindowsRadios())
                return Track(ObjectAt(context._factory, 9), typeof(IRadioAccessCompleted), op => Integer(op, 8));
        }

        private Task<IntPtr> GetListAsync()
        {
            return Track(ObjectAt(_factory, 6), typeof(IRadioListCompleted), op => ObjectAt(op, 8));
        }

        private void Visit(Action<WirelessKind, IntPtr> visit, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            var pending = GetListAsync();
            // Visit only runs on an MTA. Dispose a late list even when its caller has left.
            IntPtr list;
            try
            {
                if (!pending.Wait(5000, token)) throw new TimeoutException();
                list = pending.GetAwaiter().GetResult();
            }
            catch
            {
                pending.ContinueWith(t =>
                {
                    if (t.Status == TaskStatus.RanToCompletion) Release(t.Result);
                    else if (t.IsFaulted) GC.KeepAlive(t.Exception);
                }, TaskScheduler.Default);
                throw;
            }
            VisitList(list, visit, token);
        }

        private static void VisitList(IntPtr list, Action<WirelessKind, IntPtr> visit, CancellationToken token)
        {
            try
            {
                int count = Integer(list, 7); // IVectorView<Radio>.Size
                for (int i = 0; i < count; i++)
                {
                    token.ThrowIfCancellationRequested();
                    IntPtr radio;
                    Check(Method<IndexedObject>(list, 6)(list, i, out radio)); // GetAt
                    try { visit((WirelessKind)Integer(radio, 11), radio); }
                    finally { Release(radio); }
                }
            }
            finally { Release(list); }
        }

        private static RadioPowerState State(IntPtr radio)
        {
            int value = Integer(radio, 9);
            return value >= 1 && value <= 3 ? (RadioPowerState)value : RadioPowerState.Unknown;
        }

        // GetConnectedSsid returns just the network name when Windows restricts the more detailed
        // WLAN_CONNECTION_ATTRIBUTES (which also contains the access point's physical address).
        internal static void ReadConnectedSsid(SessionHardwareSnapshot snapshot, CancellationToken token)
        {
            try
            {
                using (var context = new WindowsRadios("Windows.Networking.Connectivity.NetworkInformation",
                    new Guid("5074F851-950D-4165-9C15-365619481EEA")))
                {
                    IntPtr profiles = ObjectAt(context._factory, 6); // GetConnectionProfiles
                    try
                    {
                        int count = Integer(profiles, 7);
                        for (int i = 0; i < count; i++)
                        {
                            token.ThrowIfCancellationRequested();
                            IntPtr profile;
                            Check(Method<IndexedObject>(profiles, 6)(profiles, i, out profile));
                            try
                            {
                                if (Integer(profile, 7) == 0) continue; // NetworkConnectivityLevel.None
                                string ssid = ProfileSsid(profile);
                                WindowsWlan.RecordSsid(snapshot, ssid, false);
                                if (snapshot.WifiSsid != null) { snapshot.WifiConnected = true; return; }
                            }
                            catch (UnauthorizedAccessException) { WindowsWlan.RecordSsid(snapshot, null, true); }
                            catch (COMException ex) { WindowsWlan.RecordSsid(snapshot, null, ex.ErrorCode == unchecked((int)0x80070005)); }
                            finally { Release(profile); }
                        }
                    }
                    finally { Release(profiles); }
                }
            }
            catch (OperationCanceledException) { token.ThrowIfCancellationRequested(); }
            catch (UnauthorizedAccessException) { WindowsWlan.RecordSsid(snapshot, null, true); }
            catch (Exception) { }
        }

        private static string ProfileSsid(IntPtr profile)
        {
            Guid iid = new Guid("E2045145-4C9F-400C-9150-7EC7D6E2888A");
            IntPtr profile2 = IntPtr.Zero, details = IntPtr.Zero, ssid = IntPtr.Zero;
            try
            {
                if (Marshal.QueryInterface(profile, ref iid, out profile2) < 0) return null;
                byte wlan;
                Check(Method<GetByte>(profile2, 7)(profile2, out wlan));
                if (wlan == 0) return null;
                details = ObjectAt(profile2, 9); // WlanConnectionProfileDetails
                if (details == IntPtr.Zero) return null;
                ssid = ObjectAt(details, 6); // GetConnectedSsid, returns an owned HSTRING
                int length;
                IntPtr chars = WindowsGetStringRawBuffer(ssid, out length);
                return length > 0 ? WindowsWlan.DisplaySsid(Marshal.PtrToStringUni(chars, length)) : null;
            }
            finally
            {
                if (ssid != IntPtr.Zero) WindowsDeleteString(ssid);
                Release(details);
                Release(profile2);
            }
        }

        internal static void Read(SessionHardwareSnapshot snapshot, CancellationToken token)
        {
            try
            {
                using (var context = new WindowsRadios())
                {
                    int wifi = 0, bluetooth = 0;
                    context.Visit(delegate(WirelessKind kind, IntPtr radio)
                    {
                        if (kind == WirelessKind.Wifi)
                            snapshot.WifiRadioState = ++wifi == 1 ? State(radio) : RadioPowerState.Unknown;
                        else if (kind == WirelessKind.Bluetooth)
                        {
                            snapshot.BluetoothPresent = true;
                            snapshot.BluetoothRadioState = ++bluetooth == 1 ? State(radio) : RadioPowerState.Unknown;
                        }
                    }, token);
                    snapshot.WifiCanToggle = CanOfferToggle(wifi, snapshot.WifiRadioState);
                    snapshot.BluetoothCanToggle = CanOfferToggle(bluetooth, snapshot.BluetoothRadioState);
                }
            }
            catch (OperationCanceledException) { token.ThrowIfCancellationRequested(); }
            catch (Exception) { /* Enumeration and access can fail independently. Preserve observed readings. */ }
        }

        internal static bool CanOfferToggle(int count, RadioPowerState? state)
        {
            return count == 1 && (state == RadioPowerState.On || state == RadioPowerState.Off);
        }

        internal static async Task<RadioEndpoint> OpenAsync(WirelessKind kind, CancellationToken token)
        {
            IntPtr selected = IntPtr.Zero;
            try
            {
                Task<IntPtr> pending;
                using (var context = new WindowsRadios()) pending = context.GetListAsync();
                // A write transaction retains its gate through enumeration even if its caller has left.
                IntPtr list = await pending.ConfigureAwait(false);
                VisitList(list, delegate(WirelessKind found, IntPtr radio)
                {
                    if (found != kind) return;
                    if (selected != IntPtr.Zero) throw new InvalidOperationException("检测到多个同类无线电，请在系统设置中选择设备。");
                    Marshal.AddRef(radio);
                    selected = radio;
                }, token);
                if (selected == IntPtr.Zero) throw new InvalidOperationException("未找到无线电设备。");
                return new RadioEndpoint(() => State(selected), delegate(RadioPowerState target, CancellationToken ct)
                {
                    ct.ThrowIfCancellationRequested();
                    IntPtr operation;
                    Check(Method<IndexedObject>(selected, 6)(selected, (int)target, out operation)); // SetStateAsync
                    return Track(operation, typeof(IRadioAccessCompleted), op => Integer(op, 8));
                }, delegate { Release(selected); });
            }
            catch { Release(selected); throw; }
        }
    }
}

