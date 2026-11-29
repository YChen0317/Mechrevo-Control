using System;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    public interface IDeviceClient : IDisposable
    {
        event EventHandler<DeviceClientState> StateChanged;
        event EventHandler<HotkeyEventData> HotkeyReceived;

        DeviceClientState GetState();
        void Start();
        void Stop();
        Task RefreshNowAsync(CancellationToken cancellationToken);
        Task<ModeSwitchResult> SetPerformanceModeAsync(string targetMode, CancellationToken cancellationToken);
    }
}
