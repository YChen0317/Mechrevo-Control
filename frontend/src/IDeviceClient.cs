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
        void SetStatusSubscriptionActive(bool active);
        void Stop();
        Task RefreshNowAsync(CancellationToken cancellationToken);
        Task<PolicySwitchResult> SetPerformancePolicyAsync(string policy, bool smartOnBattery, CancellationToken ct);
        Task<DailySmoothResult> SetDailySmoothAsync(bool enabled, CancellationToken ct);
        Task<ModeSwitchResult> SetPerformanceModeAsync(string targetMode, CancellationToken cancellationToken);
    }
}
