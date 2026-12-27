use super::*;
pub const N: usize = 15;
pub const NAMES: [&str; N] = [
    "Start",
    "Search",
    "Task View",
    "Apps & pins",
    "Clock",
    "Media",
    "System tray",
    "Notifications",
    "Clipboard",
    "Network",
    "Volume",
    "CPU & RAM",
    "Control Center",
    "Show desktop",
    "Settings",
];
const MODULES: [Item; N] = [
    Start, Search, Tasks, Explorer, Clock, Music, Tray, Alerts, Clipboard, Network, Sound, Stats,
    Controls, Desktop, Options,
];
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Style {
    pub order: [usize; N],
    pub zones: [u8; N],
    pub accent: [u8; 3],
    pub spacing: u32,
    pub scale: u32,
    pub custom: bool,
    pub app_icons: bool,
    pub meter: bool,
    pub glass: bool,
    other_opacity: u8,
    other_diffusion: u32,
    pub reflection: u32,
    // Liquid Glass: how far the bevel bends light, and how rich colours look
    // through it. 50 is the middle for both.
    pub refraction: u32,
    pub colour: u32,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            order: std::array::from_fn(|i| i),
            zones: [0, 0, 0, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2],
            accent: [144, 204, 255],
            spacing: 6,
            scale: 95,
            custom: false,
            app_icons: true,
            meter: true,
            glass: false,
            other_opacity: 145,
            other_diffusion: 65,
            reflection: 65,
            refraction: 50,
            colour: 50,
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Preset {
    height: u32,
    gap: u32,
    radius: u32,
    top: bool,
    blur: bool,
    pub full: bool,
    diffusion: u32,
    tint: [u8; 3],
    opacity: u8,
    pub style: Style,
}
impl Default for Preset {
    fn default() -> Self {
        Self {
            height: 32,
            gap: 8,
            radius: 50,
            top: true,
            blur: false,
            full: false,
            diffusion: 0,
            tint: [33, 22, 32],
            opacity: 221,
            style: Style {
                accent: [247, 182, 211],
                ..Style::default()
            },
        }
    }
}
impl Settings {
    pub fn glass_enabled(&self) -> bool {
        self.liquid_glass.unwrap_or(!self.rose || self.style.glass)
    }
    pub fn native_blur(&self) -> bool {
        self.glass_enabled() && self.blur && !self.rose
    }
    // Every other Prism window is a deep shade of the bar's colour, with its
    // cards and sidebars a lighter one.
    pub fn surface(&self) -> [u8; 3] {
        self.shade().map(|c| c / 4 + 8)
    }
    pub fn card(&self) -> [u8; 3] {
        self.shade().map(|c| (c as u32 * 3 / 4) as u8)
    }
    // The tint, greyed a little under glass, and never so pale that white text
    // on it is lost.
    fn shade(&self) -> [u8; 3] {
        let grey = [72, 66, 76];
        std::array::from_fn(|k| {
            let c = if self.glass_enabled() {
                ((self.tint[k] as u32 + grey[k]) / 2) as u8
            } else {
                self.tint[k]
            };
            c.min(110)
        })
    }
    pub fn set_glass(&mut self, enabled: bool) {
        if enabled && self.rose && !self.style.glass {
            self.toggle_rose_glass();
        }
        self.liquid_glass = Some(enabled);
    }
    pub fn reflection_strength(&self) -> u32 {
        if self.rose {
            self.style.reflection
        } else {
            self.reflection
        }
    }
    pub fn toggle_rose_glass(&mut self) {
        if !self.rose {
            return;
        }
        self.style.glass = !self.style.glass;
        // Remember each material's opacity and diffusion independently.
        std::mem::swap(&mut self.opacity, &mut self.style.other_opacity);
        std::mem::swap(&mut self.diffusion, &mut self.style.other_diffusion);
    }

    // Match the built-in layout before the first manual edit.
    pub fn sync_sections(&mut self) {
        if self.rose || self.style.custom {
            return;
        }
        self.style.order = [11, 0, 1, 2, 3, 6, 7, 12, 4, 13, 14, 5, 8, 9, 10];
        self.style.zones = [1, 1, 1, 1, 2, 3, 3, 3, 3, 3, 3, 3, 2, 2, 2];
        if self.full {
            self.style.zones[11] = 0;
            self.style.zones[6] = 2;
            self.style.zones[7] = 2;
        }
    }

    pub fn select_style(&mut self, mode: usize) {
        if self.rose != (mode == 2) {
            self.rose = !self.rose;
            macro_rules! swap{($($key:ident),*)=>{$(std::mem::swap(&mut self.$key,&mut self.alternate.$key);)*}}
            swap!(
                height, gap, radius, top, blur, full, diffusion, tint, opacity, style
            );
            self.validate_style();
        }
        if self.liquid_glass == Some(true) && self.rose && !self.style.glass {
            self.toggle_rose_glass();
        }
        self.full = mode == 1;
        self.sync_sections();
    }
    pub fn validate_style(&mut self) {
        let mut order = self.style.order;
        order.sort();
        if order != std::array::from_fn(|i| i) {
            self.style.order = Style::default().order;
        }
        for zone in &mut self.style.zones {
            *zone = (*zone).min(3);
        }
        self.style.spacing = self.style.spacing.min(24);
        self.style.other_diffusion = self.style.other_diffusion.min(100);
        self.style.reflection = self.style.reflection.min(100);
        self.style.refraction = self.style.refraction.min(100);
        self.style.colour = self.style.colour.min(100);
        self.style.scale = self.style.scale.clamp(55, 120);
        self.height = self.height.clamp(26, 96);
        self.gap = self.gap.min(200);
        self.radius = self.radius.min(50);
        self.diffusion = self.diffusion.min(100);
        if self.rose {
            self.blur = false;
            self.full = false;
        }
    }
}
pub fn layout(s: &Settings, work: RECT, dpi: u32, count: usize) -> Layout {
    let avail = work.right - work.left;
    let h = ((s.height * dpi / 96) as i32).clamp(16, (avail / 6).max(16));
    let padding = h / 3;
    let gap = (s.style.spacing * dpi / 96) as i32;
    let mut groups: [Vec<(Item, i32)>; 3] = Default::default();
    let mut used = 0;
    for &index in &s.style.order {
        let zone = s.style.zones[index] as usize;
        if zone > 2 {
            continue;
        }
        let item = MODULES[index];
        if item == Clock && s.show_battery && s.battery.is_some() {
            let width = if s.rose { h * 25 / 10 } else { h * 15 / 10 };
            groups[zone].push((Battery, width + gap));
            used += width + gap;
        }
        let width = match item {
            Clock if !s.rose => h * 14 / 10,
            Stats if !s.rose => 2 * h,
            _ if !s.rose => h * 82 / 100,
            Clock if s.seconds => h * 29 / 10,
            Clock => h * 22 / 10,
            Sound | Stats => h * 23 / 10,
            Music => h * 21 / 10,
            _ => h,
        };
        groups[zone].push((item, width + gap));
        used += width + gap;
    }
    if used == 0 {
        groups[2].push((Options, h));
        used = h;
    }
    let unit = (if s.rose {
        if s.style.app_icons { h } else { h * 85 / 100 }
    } else {
        h * 82 / 100 + gap
    })
    .max(14);
    let room = ((avail - 2 * padding - used) / unit).max(1) as usize;
    for group in &mut groups {
        if let Some(i) = group.iter().position(|b| b.0 == Explorer) {
            let mut apps = if s.windows_pins_imported {
                vec![]
            } else {
                vec![(Explorer, unit)]
            };
            for n in 0..count.min(room) {
                apps.push((
                    if n + 1 == room && count > room {
                        More
                    } else {
                        Window(n)
                    },
                    unit,
                ));
            }
            group.splice(i..=i, apps);
        }
    }
    if groups.iter().all(Vec::is_empty) {
        groups[2].push((Options, h));
    }
    let sizes = groups
        .each_ref()
        .map(|g| g.iter().map(|b| b.1).sum::<i32>());
    let total = sizes.iter().sum::<i32>();
    let width = if s.rose || s.full {
        avail
    } else {
        (total + padding * 2).min(avail)
    };
    let ratio = ((width - padding * 2) as f32 / total as f32).min(1.);
    let sizes = sizes.map(|n| (n as f32 * ratio) as i32);
    let right = width - padding - sizes[2];
    let center = ((width - sizes[1]) / 2)
        .max(padding + sizes[0])
        .min(right - sizes[1]);
    let mut buttons = vec![];
    for (group, mut x) in groups.into_iter().zip([padding, center, right]) {
        for (item, width) in group {
            let bw = (width as f32 * ratio).floor() as i32;
            buttons.push((item, x, bw));
            x += bw;
        }
    }
    let margin = if s.full { 0 } else { (s.gap * dpi / 96) as i32 };
    Layout {
        w: width,
        h,
        x: work.left + (avail - width) / 2,
        y: if s.top {
            work.top + margin
        } else {
            work.bottom - h - margin
        },
        buttons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn global_material_persists_across_layouts() {
        let mut s = Settings {
            blur: true,
            ..Default::default()
        };
        s.set_glass(false);
        for mode in [2, 0, 1, 2] {
            s.select_style(mode);
            assert!(!s.glass_enabled() && !s.native_blur() && s.animate);
        }
        let mut s: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(!s.glass_enabled());
        s.set_glass(true);
        assert!(s.glass_enabled() && s.style.glass);
        s.select_style(0);
        assert!(s.native_blur());
    }
    #[test]
    fn settings_saved_before_the_glass_controls_get_their_middle() {
        let old: Style = serde_json::from_str(r#"{"reflection":30}"#).unwrap();
        assert_eq!((old.reflection, old.refraction, old.colour), (30, 50, 50));
    }
    #[test]
    fn other_windows_follow_the_bar_colour_and_stay_dark() {
        let mut s = Settings {
            tint: [255, 250, 255],
            ..Default::default()
        };
        assert_eq!((s.surface(), s.card()), ([35; 3], [82; 3]));
        (s.tint, s.liquid_glass) = ([65, 32, 89], Some(false));
        assert_eq!((s.surface(), s.card()), ([24, 16, 30], [48, 24, 66]));
    }
    #[test]
    fn rose_uses_icons_for_new_and_existing_layouts() {
        let mut s = Settings::default();
        s.select_style(2);
        assert!(s.style.app_icons);
        let mut legacy: Style = serde_json::from_str(r#"{"numbers":true,"scale":90}"#).unwrap();
        assert!(legacy.app_icons);
        assert_eq!(legacy.scale, 90);
        legacy.app_icons = false;
        assert!(
            !serde_json::from_str::<Style>(&serde_json::to_string(&legacy).unwrap())
                .unwrap()
                .app_icons
        );
    }
    #[test]
    fn rose_glass_round_trip() {
        let mut s = Settings::default();
        let dock = (s.opacity, s.diffusion, s.reflection_strength());
        s.select_style(2);
        assert!(!s.glass_enabled());
        let matte = (s.opacity, s.diffusion);
        s.toggle_rose_glass();
        assert!(s.glass_enabled() && s.diffusion > 0);
        s.opacity = 129;
        s.diffusion = 0;
        s.style.reflection = 37;
        s.select_style(0);
        assert_eq!(dock, (s.opacity, s.diffusion, s.reflection_strength()));
        let mut restored: Settings =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        restored.select_style(2);
        assert!(restored.glass_enabled());
        restored.toggle_rose_glass();
        assert_eq!(matte, (restored.opacity, restored.diffusion));
        restored.toggle_rose_glass();
        assert_eq!(
            (129, 0, 37),
            (
                restored.opacity,
                restored.diffusion,
                restored.reflection_strength()
            )
        );
    }
    #[test]
    fn rose_preserves_dock_and_pins() {
        let mut s = Settings {
            full: true,
            height: 48,
            pins: vec!["sample.exe".into()],
            ..Settings::default()
        };
        s.select_style(2);
        assert!(s.rose && s.top && !s.full);
        s.style.scale = 110;
        s.select_style(1);
        assert_eq!(s.height, 48);
        assert_eq!(s.style.scale, 95);
        assert!(s.full && !s.rose);
        s.select_style(2);
        assert_eq!(s.style.scale, 110);
        assert_eq!(s.pins, ["sample.exe"]);
    }
    #[test]
    fn narrow_layout_and_empty_layout_remain_accessible() {
        let mut s = Settings::default();
        s.select_style(2);
        let work = RECT {
            right: 780,
            bottom: 600,
            ..Default::default()
        };
        let bar = layout(&s, work, 144, 42);
        assert!(bar.buttons.iter().any(|b| b.0 == More));
        for pair in bar.buttons.windows(2) {
            assert!(pair[0].1 + pair[0].2 <= pair[1].1);
        }
        s.style.zones.fill(3);
        let bar = layout(&s, work, 144, 42);
        assert_eq!(bar.buttons.len(), 1);
        assert!(bar.buttons[0].0 == Options);
    }
}
