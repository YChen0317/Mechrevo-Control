using System;

namespace MechrevoControl.Frontend
{
    public sealed class RevisionTracker
    {
        private readonly object _gate = new object();
        private string _statusInstanceId;
        private long _statusRevision;
        private int? _deviceGeneration;

        private string _hotkeyInstanceId;
        private long _hotkeyRevision;

        public bool AcceptStatus(DeviceSnapshot snapshot, out bool needsCapabilitiesRefresh)
        {
            needsCapabilitiesRefresh = false;
            if (snapshot == null)
            {
                return false;
            }

            lock (_gate)
            {
                if (string.IsNullOrEmpty(_statusInstanceId))
                {
                    _statusInstanceId = snapshot.InstanceId;
                    _statusRevision = snapshot.Revision;
                    _deviceGeneration = snapshot.DeviceGeneration;
                    needsCapabilitiesRefresh = true;
                    return true;
                }

                if (!string.Equals(_statusInstanceId, snapshot.InstanceId, StringComparison.Ordinal))
                {
                    _statusInstanceId = snapshot.InstanceId;
                    _statusRevision = snapshot.Revision;
                    _deviceGeneration = snapshot.DeviceGeneration;
                    needsCapabilitiesRefresh = true;
                    return true;
                }

                if (snapshot.DeviceGeneration.HasValue && _deviceGeneration.HasValue)
                {
                    if (snapshot.DeviceGeneration.Value < _deviceGeneration.Value)
                    {
                        return false;
                    }
                    if (snapshot.DeviceGeneration.Value > _deviceGeneration.Value)
                    {
                        _deviceGeneration = snapshot.DeviceGeneration;
                        if (snapshot.Revision > _statusRevision)
                        {
                            _statusRevision = snapshot.Revision;
                        }
                        needsCapabilitiesRefresh = true;
                        return true;
                    }
                }
                else if (snapshot.DeviceGeneration.HasValue && !_deviceGeneration.HasValue)
                {
                    _deviceGeneration = snapshot.DeviceGeneration;
                    needsCapabilitiesRefresh = true;
                }

                if (snapshot.Revision <= _statusRevision)
                {
                    return false;
                }

                if (snapshot.Revision > _statusRevision + 1)
                {
                    needsCapabilitiesRefresh = true;
                }

                _statusRevision = snapshot.Revision;
                return true;
            }
        }

        public bool AcceptHotkey(string instanceId, long revision)
        {
            bool gapDetected;
            return AcceptHotkey(instanceId, revision, out gapDetected);
        }

        public bool AcceptHotkey(string instanceId, long revision, out bool gapDetected)
        {
            gapDetected = false;
            if (revision <= 0)
            {
                return false;
            }

            lock (_gate)
            {
                if (string.IsNullOrEmpty(_hotkeyInstanceId) ||
                    !string.Equals(_hotkeyInstanceId, instanceId, StringComparison.Ordinal))
                {
                    _hotkeyInstanceId = instanceId;
                    _hotkeyRevision = revision;
                    return true;
                }

                if (revision <= _hotkeyRevision)
                {
                    return false;
                }

                gapDetected = _hotkeyRevision > 0 && revision - _hotkeyRevision > 1;
                _hotkeyRevision = revision;
                return true;
            }
        }

        public bool AcceptHotkeyHeartbeat(string instanceId, long revision)
        {
            lock (_gate)
            {
                // Do not advance _hotkeyRevision from heartbeats: the backend may increment
                // hotkeyRevision for an event before reading it for a heartbeat, so advancing
                // on heartbeat could drop the immediately following live hotkey event.
                if (string.IsNullOrEmpty(_hotkeyInstanceId) ||
                    !string.Equals(_hotkeyInstanceId, instanceId, StringComparison.Ordinal))
                {
                    _hotkeyInstanceId = instanceId;
                    _hotkeyRevision = 0;
                    return true;
                }
                return true;
            }
        }

        public void Reset()
        {
            lock (_gate)
            {
                _statusInstanceId = null;
                _statusRevision = 0;
                _deviceGeneration = null;
                _hotkeyInstanceId = null;
                _hotkeyRevision = 0;
            }
        }
    }
}
