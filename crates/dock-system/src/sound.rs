//! How loud the computer and each app is, which device plays, and the microphone.

use dock_core::speech::say;

use std::{ptr::null, sync::Arc, time::Duration};

use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{PROPERTYKEY, S_OK},
        Media::Audio::{
            Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl},
            *,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ},
    },
    core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result, implement, interface, w},
};

use crate::{
    log,
    programs::{name_of, program, take},
    watch::Watch,
};

/// Plays the alarm the user chose in Windows, or else the sound of a notification.
/// Returns at once.
pub fn ring() {
    let how = SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
    // SAFETY: The names end with a zero.
    unsafe {
        if !PlaySoundW(w!("Notification.Looping.Alarm"), None, how).as_bool() {
            let _ = PlaySoundW(w!("SystemNotification"), None, how);
        }
    }
}

pub(crate) fn devices() -> Result<IMMDeviceEnumerator> {
    // SAFETY: A plain call.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// The device that plays unless an app chooses another one.
pub(crate) fn player(all: &IMMDeviceEnumerator) -> Result<IMMDevice> {
    // SAFETY: A plain call.
    unsafe { all.GetDefaultAudioEndpoint(eRender, eMultimedia) }
}

pub(crate) fn id_of(device: &IMMDevice) -> Result<String> {
    // SAFETY: The text is ours to free.
    unsafe { device.GetId().map(|id| take(id)) }
}

/// Hears whether another device plays now, or else that somebody changed how loud it is.
type Hear = Arc<dyn Fn(bool) + Send + Sync>;

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
struct Ears(Hear);

impl IAudioEndpointVolumeCallback_Impl for Ears_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        (self.0)(false);
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Ears_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eMultimedia) {
            (self.0)(true);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// The device that plays now. The calling thread needs COM.
pub struct Sound {
    all: IMMDeviceEnumerator,
    devices: IMMNotificationClient,
    loudness: IAudioEndpointVolumeCallback,
    /// `None` without any device.
    now: Option<IAudioEndpointVolume>,
}

impl Sound {
    /// `on` hears, on a thread of Windows, that it is louder now, or, with `true`, that another
    /// device plays: `renew` then.
    pub fn new(on: impl Fn(bool) + Send + Sync + 'static) -> Result<Self> {
        let hear: Hear = Arc::new(on);
        let (all, devices): (_, IMMNotificationClient) = (devices()?, Ears(hear.clone()).into());
        // SAFETY: Taken back in `drop`.
        unsafe { all.RegisterEndpointNotificationCallback(&devices)? };
        let mut own = Self { all, devices, loudness: Ears(hear).into(), now: None };
        own.renew();
        Ok(own)
    }

    /// Turns to the device that plays now.
    pub fn renew(&mut self) {
        self.leave();
        // SAFETY: Plain COM calls.
        let now = player(&self.all).and_then(|device| unsafe { device.Activate(CLSCTX_ALL, None) }).ok();
        self.now = now.inspect(|now: &IAudioEndpointVolume| {
            // SAFETY: Taken back in `leave`. Without it the numbers only come later.
            let _ = unsafe { now.RegisterControlChangeNotify(&self.loudness) };
        });
    }

    fn leave(&mut self) {
        if let Some(now) = self.now.take() {
            // SAFETY: What `renew` registered.
            let _ = unsafe { now.UnregisterControlChangeNotify(&self.loudness) };
        }
    }

    /// From 0 to 1, and whether it is muted. `None` without any device.
    pub fn get(&self) -> Option<(f32, bool)> {
        let now = self.now.as_ref()?;
        // SAFETY: Plain COM calls.
        unsafe { Some((now.GetMasterVolumeLevelScalar().ok()?, now.GetMute().ok()?.as_bool())) }
    }

    /// Setting it also ends muting, as with the keys.
    pub fn set(&self, volume: f32) {
        if let Some(now) = &self.now {
            // SAFETY: Plain COM calls. A device that was just unplugged refuses them.
            let _ = unsafe { now.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), null()) };
        }
        if volume > 0.0 {
            self.mute(false);
        }
    }

    pub fn mute(&self, on: bool) {
        if let Some(now) = &self.now {
            // SAFETY: As above.
            let _ = unsafe { now.SetMute(on, null()) };
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.leave();
        // SAFETY: What `new` registered.
        let _ = unsafe { self.all.UnregisterEndpointNotificationCallback(&self.devices) };
    }
}

/// An app that plays something, or did a moment ago.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    /// The program, or nothing for the sounds of Windows itself.
    pub exe: String,
    pub name: String,
    /// From 0 to 1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Whether apps get this one unless they choose another.
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mix {
    pub voices: Vec<Voice>,
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    /// Whether the microphone is muted. `None` without any.
    pub mic: Option<bool>,
    /// From 0 to 1.
    pub mic_level: f32,
}

pub struct Mixer {
    all: IMMDeviceEnumerator,
    /// The voices, and what Windows knows each by: a program may have several.
    voices: Vec<(Voice, Vec<ISimpleAudioVolume>)>,
    /// The microphones that apps get unless they choose another.
    mics: Vec<IAudioEndpointVolume>,
    mix: Mix,
}

/// Follows the apps, the devices and the microphone; `look_at_mic` is much less work.
pub fn watch_mixer(on: impl Fn(Mix) + Send + 'static) -> Watch<Mixer> {
    let make = |_: &_| {
        let mut mixer = Mixer { all: devices()?, voices: Vec::new(), mics: Vec::new(), mix: Mix::default() };
        mixer.look();
        Ok(mixer)
    };
    Watch::new("mixer", Duration::ZERO, make, |mixer| mixer.mix.clone(), on)
}

impl Watch<Mixer> {
    pub fn look_at_all(&self) {
        self.tell(Mixer::look);
    }

    pub fn look_at_mic(&self) {
        self.tell(|mixer| {
            let was = (mixer.mix.mic, mixer.mix.mic_level);
            mixer.look_at_mic();
            was != (mixer.mix.mic, mixer.mix.mic_level)
        });
    }

    pub fn mute_mic(&self, on: bool) {
        self.tell(move |mixer| {
            // SAFETY: Plain COM call. One that was just unplugged refuses it.
            mixer.mics.iter().for_each(|one| drop(unsafe { one.SetMute(on, null()) }));
            mixer.look_at_mic();
            true
        });
    }

    /// Setting it also ends muting.
    pub fn set_mic(&self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        self.tell(move |mixer| {
            for one in &mixer.mics {
                // SAFETY: Plain COM calls. One that was just unplugged refuses them.
                let _ = unsafe { one.SetMasterVolumeLevelScalar(level, null()) };
                if level > 0.0 {
                    // SAFETY: As above.
                    let _ = unsafe { one.SetMute(false, null()) };
                }
            }
            mixer.look_at_mic();
            false
        });
    }

    /// Setting it also ends muting.
    pub fn set(&self, exe: &str, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.with(exe, move |one| {
            // SAFETY: Plain COM calls. An app that is gone refuses them.
            unsafe {
                one.SetMasterVolume(volume, null())?;
                if volume > 0.0 { one.SetMute(false, null()) } else { Ok(()) }
            }
        });
    }

    pub fn mute(&self, exe: &str, on: bool) {
        // SAFETY: As above.
        self.with(exe, move |one| unsafe { one.SetMute(on, null()) });
    }

    fn with(&self, exe: &str, set: impl Fn(&ISimpleAudioVolume) -> Result<()> + Send + 'static) {
        let exe = exe.to_string();
        self.tell(move |mixer| {
            let all = mixer.voices.iter().filter(|(voice, _)| voice.exe == exe).flat_map(|(_, all)| all);
            // One that is gone since the last look does not matter.
            all.for_each(|one| drop(set(one)));
            false
        });
    }

    /// Lets this device play, or hear, from now on.
    pub fn choose(&self, id: &str) {
        let id = HSTRING::from(id);
        self.tell(move |mixer| {
            if let Err(e) = choose(&id) {
                log!("mixer: the device could not be chosen: {e}");
            }
            mixer.look()
        });
    }
}

impl Mixer {
    fn look(&mut self) -> bool {
        self.voices = voices(&self.all).unwrap_or_default();
        self.mix.voices = self.voices.iter().map(|(voice, _)| voice.clone()).collect();
        self.mix.outputs = ends(&self.all, eRender).unwrap_or_default();
        self.mix.inputs = ends(&self.all, eCapture).unwrap_or_default();
        // SAFETY: Plain COM calls.
        let mic =
            |role| unsafe { self.all.GetDefaultAudioEndpoint(eCapture, role).ok()?.Activate(CLSCTX_ALL, None).ok() };
        self.mics = [eConsole, eCommunications].into_iter().filter_map(mic).collect();
        self.look_at_mic();
        true
    }

    fn look_at_mic(&mut self) {
        // SAFETY: Plain COM call. One that is gone refuses it.
        let muted = |one: &IAudioEndpointVolume| unsafe { one.GetMute() }.ok().map(|on| on.as_bool());
        self.mix.mic = self.mics.iter().filter_map(muted).reduce(|a, b| a && b);
        // SAFETY: As above.
        let level = self.mics.first().and_then(|one| unsafe { one.GetMasterVolumeLevelScalar() }.ok());
        self.mix.mic_level = level.unwrap_or(0.0);
    }
}

/// Those of every device that plays, the one apps get first: an app needs a moment to follow to
/// another one, and must not be gone from the list for as long.
fn voices(all: &IMMDeviceEnumerator) -> Result<Vec<(Voice, Vec<ISimpleAudioVolume>)>> {
    let mut known = Vec::new();
    // SAFETY: Plain COM calls.
    unsafe {
        let first = player(all)?;
        add_voices(&first, &mut known)?;
        let (first, others) = (id_of(&first)?, all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?);
        for n in 0..others.GetCount()? {
            // One that was just unplugged has nothing to say.
            let other = others.Item(n).ok().filter(|other| id_of(other).is_ok_and(|id| id != first));
            other.into_iter().for_each(|other| drop(add_voices(&other, &mut known)));
        }
    }
    // Always in the same order; Windows itself comes last.
    known.sort_by_key(|(voice, _)| (voice.exe.is_empty(), voice.name.to_lowercase()));
    Ok(known)
}

/// # Safety
/// The thread needs COM.
unsafe fn add_voices(device: &IMMDevice, known: &mut Vec<(Voice, Vec<ISimpleAudioVolume>)>) -> Result<()> {
    // SAFETY: Plain COM calls.
    unsafe {
        let sessions = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        for n in 0..sessions.GetCount()? {
            let session = sessions.GetSession(n).and_then(|one| one.cast::<IAudioSessionControl2>()).ok();
            let lives = |session: &IAudioSessionControl2| session.GetState() != Ok(AudioSessionStateExpired);
            let Some(session) = session.filter(lives) else { continue };
            let own = session.IsSystemSoundsSession() == S_OK;
            let (name, exe) = if own {
                (say("Âm thanh của Windows", "Windows sounds").into(), String::new())
            } else {
                let program = program(session.GetProcessId().unwrap_or(0));
                (name_of(program.app_id.as_deref(), &program.exe), program.exe)
            };
            let Ok(volume) = session.cast::<ISimpleAudioVolume>() else { continue };
            if name.is_empty() || exe.is_empty() != own {
                continue;
            }
            if let Some((_, all)) = known.iter_mut().find(|(voice, _)| voice.exe == exe) {
                all.push(volume);
                continue;
            }
            let muted = volume.GetMute().is_ok_and(|on| on.as_bool());
            let voice = Voice { exe, name, volume: volume.GetMasterVolume().unwrap_or(1.0), muted };
            known.push((voice, vec![volume]));
        }
    }
    Ok(())
}

/// All that play, or all that hear.
fn ends(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<Device>> {
    // SAFETY: Plain COM calls.
    unsafe {
        let now = all.GetDefaultAudioEndpoint(flow, eMultimedia).and_then(|device| id_of(&device)).unwrap_or_default();
        let devices = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        let read = |n| -> Result<Device> {
            let device = devices.Item(n)?;
            let id = id_of(&device)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            Ok(Device { on: id == now, id, name })
        };
        Ok((0..devices.GetCount()?).filter_map(|n| read(n).ok()).collect())
    }
}

/// Windows has no documented way to choose the device; this is the one its own settings
/// use, unchanged since Windows 7. Only the one call that is needed has its real form.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self) -> HRESULT;
    unsafe fn get_device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn get_processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn get_share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn get_property_value(&self) -> HRESULT;
    unsafe fn set_property_value(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn choose(id: &HSTRING) -> Result<()> {
    // SAFETY: The interface was asked for by its number; the text outlives the calls.
    unsafe {
        let config: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        [eConsole, eMultimedia, eCommunications]
            .into_iter()
            .try_for_each(|role| config.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    /// Sets what is set already, so nothing is to be heard.
    #[test]
    fn it_can_be_read_and_set() {
        // SAFETY: For the thread of this test.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(sound) = Sound::new(|_| ()) else { return println!("no sound here") };
        let Some((volume, muted)) = sound.get() else { return println!("no sound here") };
        assert!((0.0..=1.0).contains(&volume));
        sound.mute(muted);
        if !muted {
            sound.set(volume);
        }
        assert_eq!(sound.get().map(|(v, m)| ((v - volume).abs() < 0.01, m)), Some((true, muted)));
    }

    /// Whichever device is chosen, the list stays as it is: nothing in the panel jumps.
    #[test]
    fn all_devices_tell_of_the_same_apps() {
        // SAFETY: For the thread of this test.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let all = devices().unwrap();
        let Ok(listed) = voices(&all) else { return println!("no sound here") };
        for end in ends(&all, eRender).unwrap() {
            let mut own = Vec::new();
            // SAFETY: As above.
            unsafe {
                let device = all.GetDevice(&HSTRING::from(end.id)).unwrap();
                add_voices(&device, &mut own).unwrap();
            }
            assert!(own.iter().all(|(voice, _)| listed.iter().any(|(known, _)| known.exe == voice.exe)));
        }
    }

    #[test]
    fn the_mixer_tells_and_takes_back_what_is_already_so() {
        let (tell, told) = channel();
        let mixer = watch_mixer(move |mix| tell.send(mix).unwrap_or(()));
        let mix = told.recv_timeout(Duration::from_secs(5)).expect("it says nothing");
        for ends in [&mix.outputs, &mix.inputs] {
            assert!(ends.is_empty() || ends.iter().filter(|one| one.on).count() == 1);
            assert!(ends.iter().all(|one| !one.name.is_empty()));
        }
        assert_eq!(mix.inputs.is_empty(), mix.mic.is_none());
        assert!((0.0..=1.0).contains(&mix.mic_level));
        for voice in &mix.voices {
            mixer.mute(&voice.exe, voice.muted);
        }
        mix.mic.iter().for_each(|muted| mixer.mute_mic(*muted));
        mixer.look_at_all();
        let again = told.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!((again.outputs, again.inputs, again.mic), (mix.outputs, mix.inputs, mix.mic));
    }
}
