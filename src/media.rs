use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::{
    Devices::{
        Bluetooth::BluetoothDevice,
        Enumeration::DeviceInformation,
        Radios::{Radio, RadioKind, RadioState},
    },
    Graphics::Imaging::*,
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation},
    Win32::{
        Media::Audio::{Endpoints::*, *},
        System::{Com::*, WinRT::*},
    },
    core::Interface,
};
#[derive(Clone, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub level: u32,
    pub muted: bool,
}
#[derive(Clone, Default, PartialEq)]
pub struct Info {
    pub network: String,
    pub connection: String,
    pub signal: Option<u8>,
    pub internet: bool,
    pub bluetooth: String,
    pub paired: Vec<String>,
    pub usage: (u32, u32),
    pub channels: Vec<Channel>,
    pub outputs: Vec<crate::devices::Device>,
    pub inputs: Vec<crate::devices::Device>,
}
fn network(info: &mut Info) {
    info.network.clear();
    info.connection.clear();
    info.signal = None;
    info.internet = false;
    if let Ok(p) = NetworkInformation::GetInternetConnectionProfile() {
        info.network = p.ProfileName().unwrap_or_default().to_string();
        info.connection = if p.IsWlanConnectionProfile().unwrap_or(false) {
            "Wi-Fi"
        } else if p.IsWwanConnectionProfile().unwrap_or(false) {
            "Mobile"
        } else {
            "Wired / VPN"
        }
        .into();
        info.signal = p.GetSignalBars().and_then(|v| v.Value()).ok();
        info.internet =
            p.GetNetworkConnectivityLevel().ok() == Some(NetworkConnectivityLevel::InternetAccess);
    }
}
fn bluetooth(info: &mut Info) {
    info.bluetooth = "Unavailable".into();
    info.paired.clear();
    if let Ok(radios) = Radio::GetRadiosAsync().and_then(|a| a.join()) {
        for radio in radios {
            if radio.Kind().ok() == Some(RadioKind::Bluetooth) {
                info.bluetooth = match radio.State().ok() {
                    Some(RadioState::On) => "On",
                    Some(RadioState::Off) => "Off",
                    _ => "Unavailable",
                }
                .into();
                break;
            }
        }
    }
    if info.bluetooth == "On"
        && let Ok(devices) = BluetoothDevice::GetDeviceSelector()
            .and_then(|q| DeviceInformation::FindAllAsyncAqsFilter(&q))
            .and_then(|a| a.join())
    {
        for d in devices {
            if let Ok(name) = d.Name()
                && !name.is_empty()
            {
                info.paired.push(name.to_string());
            }
        }
    }
}
unsafe fn process_name(pid: u32) -> String {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    if pid == 0 {
        return "System sounds".into();
    }
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h.is_null() {
        return format!("Audio session {pid}");
    }
    let mut path = [0u16; 2048];
    let mut len = path.len() as u32;
    let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len);
    CloseHandle(h);
    if ok == 0 {
        return format!("Audio session {pid}");
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    path.rsplit('\\')
        .next()
        .unwrap_or(&path)
        .trim_end_matches(".exe")
        .to_owned()
}
unsafe fn sessions(device: &IMMDevice) -> Vec<(Channel, ISimpleAudioVolume)> {
    let mut out = vec![];
    let Ok(list) = device
        .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
        .and_then(|m| m.GetSessionEnumerator())
    else {
        return out;
    };
    for i in 0..list.GetCount().unwrap_or_default() {
        let Ok(session) = list.GetSession(i) else {
            continue;
        };
        if session.GetState().ok() == Some(AudioSessionStateExpired) {
            continue;
        }
        let (Ok(control), Ok(v)) = (
            session.cast::<IAudioSessionControl2>(),
            session.cast::<ISimpleAudioVolume>(),
        ) else {
            continue;
        };
        let Ok(raw) = control.GetSessionInstanceIdentifier() else {
            continue;
        };
        if raw.0.is_null() {
            continue;
        }
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0.cast()));
        if id.is_empty() {
            continue;
        }
        let name = process_name(control.GetProcessId().unwrap_or(0));
        let level = (v.GetMasterVolume().unwrap_or(0.) * 100.).round() as u32;
        let muted = v.GetMute().is_ok_and(|v| v.as_bool());
        out.push((
            Channel {
                id,
                name,
                level,
                muted,
            },
            v,
        ));
    }
    out
}
pub enum Command {
    Volume(u32),
    Seek(f64, String),
    Mixer(String, Option<u32>),
    // Makes a sound device the default for all apps.
    Device(String),
    Page(usize),
    Refresh,
}
#[derive(Clone, Default)]
pub struct Data {
    pub volume: Option<u32>,
    pub muted: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub timeline: Option<Timeline>,
    pub art: Option<Arc<Vec<u8>>>,
    pub levels: Vec<f32>,
    pub version: u64,
    pub info: Arc<Info>,
}
#[derive(Clone)]
pub struct Timeline {
    pub duration: f64,
    pub position: f64,
    pub rate: f64,
    pub seek: bool,
    pub measured: Instant,
}
impl Timeline {
    pub fn elapsed(&self) -> f64 {
        (self.position + self.measured.elapsed().as_secs_f64() * self.rate).clamp(0., self.duration)
    }
}
fn timeline(manager: &Manager, playing: bool) -> Option<Timeline> {
    let session = manager.GetCurrentSession().ok()?;
    let time = session.GetTimelineProperties().ok()?;
    let start = time.StartTime().ok()?.Duration as f64;
    let duration = (time.EndTime().ok()?.Duration as f64 - start) / 1e7;
    if !(0.1..=864000.).contains(&duration) {
        return None;
    }
    let status = session.GetPlaybackInfo().ok()?;
    let rate = if playing {
        status
            .PlaybackRate()
            .and_then(|v| v.Value())
            .unwrap_or(1.)
            .clamp(0., 8.)
    } else {
        0.
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    let age = time
        .LastUpdatedTime()
        .ok()
        .map_or(0., |t| now - (t.UniversalTime as f64 / 1e7 - 11644473600.));
    let position = (time.Position().ok()?.Duration as f64 - start) / 1e7
        + if (0.0..duration).contains(&age) {
            rate * age
        } else {
            0.
        };
    Some(Timeline {
        duration,
        position,
        rate,
        seek: status
            .Controls()
            .and_then(|c| c.IsPlaybackPositionEnabled())
            .unwrap_or(false),
        measured: Instant::now(),
    })
}
fn artwork(props: &Properties) -> windows::core::Result<Vec<u8>> {
    let stream = props.Thumbnail()?.OpenReadAsync()?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(180)?;
    transform.SetScaledHeight(180)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    Ok(pixels.DetachPixelData()?.to_vec())
}
fn track(
    manager: &Manager,
    old: &Data,
) -> windows::core::Result<(String, String, bool, Option<Arc<Vec<u8>>>)> {
    let session = manager.GetCurrentSession()?;
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = props.Title()?.to_string();
    let artist = props.Artist()?.to_string();
    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let art = if title == old.title && artist == old.artist {
        old.art.clone()
    } else {
        artwork(&props)
            .ok()
            .filter(|v| v.len() == 180 * 180 * 4)
            .map(Arc::new)
    };
    Ok((title, artist, playing, art))
}
pub struct Feed {
    state: Arc<Mutex<Data>>,
    send: mpsc::Sender<Command>,
    page: std::cell::Cell<usize>,
}
impl Feed {
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(Data::default()));
        let target = state.clone();
        let (send, recv) = mpsc::channel::<Command>();
        std::thread::spawn(move || unsafe {
            if RoInitialize(RO_INIT_MULTITHREADED).is_err() {
                return;
            }
            let manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            let devices: Option<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
            let mut last = None;
            let mut page = usize::MAX;
            let mut usage = crate::tools::Usage::default();
            let mut mixer = vec![];
            let (radio_tx, radio_rx) = mpsc::channel();
            let mut reading = false;
            let mut radio_time: Option<Instant> = None;
            let mut volume: Option<IAudioEndpointVolume> = None;
            let mut meter: Option<IAudioMeterInformation> = None;
            let mut data = Data {
                levels: vec![0.; 42],
                ..Default::default()
            };
            loop {
                if last.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(1)) {
                    last = Some(Instant::now());
                    let mut info = (*data.info).clone();
                    if matches!(page, 0 | 4) {
                        network(&mut info);
                    }
                    if matches!(page, 0 | 6) {
                        usage.read();
                        info.usage = usage.values;
                    }
                    if matches!(page, 0 | 5)
                        && !reading
                        && radio_time.is_none_or(|t| t.elapsed() > Duration::from_secs(8))
                    {
                        let tx = radio_tx.clone();
                        reading = true;
                        radio_time = Some(Instant::now());
                        std::thread::spawn(move || {
                            let mut item = Info::default();
                            if RoInitialize(RO_INIT_MULTITHREADED).is_ok() {
                                bluetooth(&mut item);
                                RoUninitialize();
                            }
                            let _ = tx.send((item.bluetooth, item.paired));
                        });
                    }
                    mixer.clear();
                    info.channels.clear();
                    info.outputs.clear();
                    info.inputs.clear();
                    if page == 2
                        && let Some(all) = devices.as_ref()
                    {
                        info.outputs = crate::devices::list(all, false);
                        info.inputs = crate::devices::list(all, true);
                    }
                    if let Some(device) = devices
                        .as_ref()
                        .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok())
                    {
                        if page == 2 {
                            mixer = sessions(&device);
                            info.channels = mixer.iter().map(|p| p.0.clone()).collect();
                        }
                        volume = device.Activate(CLSCTX_ALL, None).ok();
                        meter = device.Activate(CLSCTX_ALL, None).ok();
                    }
                    if info != *data.info {
                        data.info = Arc::new(info);
                        data.version += 1;
                    }
                    let (t, a, p, cover) = manager
                        .as_ref()
                        .and_then(|m| track(m, &data).ok())
                        .unwrap_or_default();
                    if t != data.title || a != data.artist || p != data.playing {
                        data.version += 1;
                    }
                    data.title = t;
                    data.artist = a;
                    data.playing = p;
                    data.timeline = if page == 1 {
                        manager.as_ref().and_then(|mgr| timeline(mgr, p))
                    } else {
                        None
                    };
                    data.art = cover;
                }
                if let Ok((state, names)) = radio_rx.try_recv() {
                    reading = false;
                    let info = Arc::make_mut(&mut data.info);
                    info.bluetooth = state;
                    info.paired = names;
                    data.version += 1;
                }
                let v = volume
                    .as_ref()
                    .and_then(|v| v.GetMasterVolumeLevelScalar().ok())
                    .map(|x| (x * 100.).round() as u32);
                let mute = volume
                    .as_ref()
                    .is_some_and(|v| v.GetMute().is_ok_and(|val| val.as_bool()));
                let peak = meter
                    .as_ref()
                    .and_then(|m| m.GetPeakValue().ok())
                    .unwrap_or(0.)
                    .clamp(0., 1.);
                if v != data.volume
                    || mute != data.muted
                    || peak > 0.001
                    || data.levels.iter().any(|a| *a > 0.001)
                {
                    data.version += 1;
                }
                data.volume = v;
                data.muted = mute;
                data.levels.rotate_left(1);
                data.levels[41] = peak;
                *target.lock().unwrap() = data.clone();
                match recv.recv_timeout(Duration::from_millis(55)) {
                    Ok(Command::Seek(fraction, title)) => {
                        if data.title == title
                            && data.timeline.as_ref().is_some_and(|t| t.seek)
                            && let Some(session) =
                                manager.as_ref().and_then(|m| m.GetCurrentSession().ok())
                            && let Ok(time) = session.GetTimelineProperties()
                            && let (Ok(start), Ok(end)) = (time.StartTime(), time.EndTime())
                        {
                            let pos = start.Duration as f64
                                + fraction.clamp(0., 1.)
                                    * (end.Duration as f64 - start.Duration as f64);
                            let _ = session
                                .TryChangePlaybackPositionAsync(pos as i64)
                                .and_then(|op| op.join());
                            last = None;
                        }
                    }
                    Ok(Command::Device(id)) => {
                        crate::devices::choose(&id);
                        last = None;
                    }
                    Ok(Command::Page(next)) => {
                        page = next;
                        last = None;
                    }
                    Ok(Command::Refresh) => {
                        last = None;
                        radio_time = None;
                    }
                    Ok(Command::Mixer(id, value)) => {
                        if let Some((ch, v)) = mixer.iter_mut().find(|p| p.0.id == id) {
                            match value {
                                Some(level) => {
                                    if v.SetMasterVolume(
                                        level.min(100) as f32 / 100.,
                                        std::ptr::null(),
                                    )
                                    .is_ok()
                                    {
                                        ch.level = level;
                                    }
                                }
                                None => {
                                    if v.SetMute(!ch.muted, std::ptr::null()).is_ok() {
                                        ch.muted = !ch.muted;
                                    }
                                }
                            }
                            if let Some(row) = Arc::make_mut(&mut data.info)
                                .channels
                                .iter_mut()
                                .find(|r| r.id == id)
                            {
                                *row = ch.clone();
                            }
                            data.version += 1;
                        }
                    }
                    Ok(Command::Volume(level)) => {
                        if let Some(v) = &volume {
                            let _ = v.SetMasterVolumeLevelScalar(
                                level.min(100) as f32 / 100.,
                                std::ptr::null(),
                            );
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
            }
        });
        Self {
            state,
            send,
            page: std::cell::Cell::new(usize::MAX),
        }
    }
    pub fn snapshot(&self) -> Data {
        self.state.lock().unwrap().clone()
    }
    pub fn volume(&self, v: u32) {
        self.command(Command::Volume(v));
    }
    pub fn command(&self, cmd: Command) {
        let _ = self.send.send(cmd);
    }
    pub fn watch(&self, page: usize) {
        if self.page.replace(page) != page {
            self.command(Command::Page(page));
        }
    }
}
