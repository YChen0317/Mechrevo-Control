use super::kernel::err;
use crate::{
    protocol::Result,
    session::{Command, Session, Switch},
};
use windows::Win32::{
    Media::Audio::{Endpoints::IAudioEndpointVolume, *},
    System::Com::*,
};

fn endpoint(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe {
        let device: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        device
            .GetDefaultAudioEndpoint(flow, eMultimedia)
            .map_err(err)?
            .Activate(CLSCTX_ALL, None)
            .map_err(err)
    }
}
fn volume(ep: &IAudioEndpointVolume) -> Option<u8> {
    let v = unsafe { ep.GetMasterVolumeLevelScalar() }.ok()?;
    (0.0..=1.0).contains(&v).then_some((v * 100.).round() as u8)
}
fn muted(ep: &IAudioEndpointVolume) -> Option<bool> {
    unsafe { ep.GetMute() }.ok().map(|v| v.as_bool())
}
pub fn read(s: &mut Session) {
    if let Ok(ep) = endpoint(eRender) {
        s.volume = volume(&ep);
        s.speaker_muted = muted(&ep);
    }
    if let Ok(ep) = endpoint(eCapture) {
        s.mic_muted = muted(&ep);
    }
}
pub fn set(cmd: Command, expected: &Session, valid: &dyn Fn() -> bool) -> Result<()> {
    let failure = || "音频状态已改变或读回不符，请刷新".to_owned();
    let ep = endpoint(if matches!(cmd, Command::Set(Switch::Mic, _)) {
        eCapture
    } else {
        eRender
    })?;
    match cmd {
        Command::Volume(v) if v <= 100 => {
            let before = volume(&ep).ok_or_else(failure)?;
            if Some(before) != expected.volume || !valid() {
                return Err(failure());
            }
            if v != before {
                unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100., std::ptr::null()) }
                    .map_err(err)?;
            }
            if volume(&ep) != Some(v) {
                return Err(failure());
            }
        }
        Command::Set(kind @ (Switch::Speaker | Switch::Mic), v) => {
            let before = muted(&ep).ok_or_else(failure)?;
            if Some(before) != expected.toggled(kind) || !valid() {
                return Err(failure());
            }
            if v != before {
                unsafe { ep.SetMute(v, std::ptr::null()) }.map_err(err)?;
            }
            if muted(&ep) != Some(v) {
                return Err(failure());
            }
        }
        _ => return Err(failure()),
    }
    Ok(())
}
