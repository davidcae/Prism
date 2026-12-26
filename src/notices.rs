// Windows' notifications, read and dismissed through its own listener.
use windows::{
    UI::Notifications::{
        KnownNotificationBindings, Management::UserNotificationListener,
        Management::UserNotificationListenerAccessStatus as Access, NotificationKinds,
        UserNotification,
    },
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
};

#[derive(Clone, Default)]
pub struct Notice {
    pub id: u32,
    pub app: String,
    // The app's identity, which is what opens it.
    pub source: String,
    pub lines: Vec<String>,
    // Windows' clock: tenths of a microsecond since 1601.
    pub at: i64,
}

// The calls wait on Windows, so they run apart from the bar's own thread.
fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        let ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = work();
        if ready {
            CoUninitialize();
        }
        result
    })
    .join()
    .ok()
}

fn text(n: &UserNotification) -> windows::core::Result<Vec<String>> {
    let binding = n
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut lines = Vec::new();
    for element in binding.GetTextElements()? {
        let text = element.Text()?.to_string();
        lines.extend(
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from),
        );
    }
    Ok(lines)
}

// Every notification is listed, even one that says little about itself, so that
// "Clear all" never removes something that was not shown.
fn read(n: &UserNotification) -> windows::core::Result<Notice> {
    let app = n.AppInfo().ok();
    let app = app.as_ref();
    Ok(Notice {
        id: n.Id()?,
        app: app
            .and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok())
            .map(|n| n.to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "An app".into()),
        source: app
            .and_then(|a| a.AppUserModelId().ok())
            .map(|i| i.to_string())
            .unwrap_or_default(),
        lines: text(n).unwrap_or_default(),
        at: n.CreationTime().map(|t| t.UniversalTime).unwrap_or(0),
    })
}

// Newest first. None when Windows does not let Prism read them.
pub fn list() -> Option<Vec<Notice>> {
    apart(|| {
        let listener = UserNotificationListener::Current().ok()?;
        if listener.GetAccessStatus().ok()? != Access::Allowed {
            return None;
        }
        let all = listener
            .GetNotificationsAsync(NotificationKinds::Toast)
            .and_then(|a| a.join())
            .ok()?;
        let mut out: Vec<Notice> = all.into_iter().filter_map(|n| read(&n).ok()).collect();
        out.sort_by_key(|n| std::cmp::Reverse(n.at));
        Some(out)
    })
    .flatten()
}

pub fn dismiss(id: u32) {
    apart(move || UserNotificationListener::Current().and_then(|l| l.RemoveNotification(id)));
}

pub fn clear() {
    apart(|| UserNotificationListener::Current().and_then(|l| l.ClearNotifications()));
}

// How long ago, in the shortest words that say it.
pub fn age(at: i64, now: i64) -> String {
    let minutes = (now - at).max(0) / 600_000_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", minutes / 60),
        _ => format!("{} d", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    // Touches only the notification the test run itself sent, by its title.
    #[test]
    #[ignore = "needs the toast titled 'Prism test notification'"]
    fn dismisses_only_the_test_notification() {
        let mine = || {
            super::list()
                .unwrap_or_default()
                .into_iter()
                .filter(|n| {
                    n.lines
                        .first()
                        .is_some_and(|l| l == "Prism test notification")
                })
                .collect::<Vec<_>>()
        };
        let found = mine();
        println!("test notification found: {}", found.len());
        for n in &found {
            println!("from {} with {} lines", n.app, n.lines.len());
            super::dismiss(n.id);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        println!("left after dismissing: {}", mine().len());
    }

    // Prints counts and a time only, never what the notifications say.
    #[test]
    #[ignore = "reads the real notification list"]
    fn lists_every_notification() {
        use windows::UI::Notifications::{Management::UserNotificationListener, NotificationKinds};
        let start = std::time::Instant::now();
        let listed = super::list();
        println!(
            "listed {:?} in {:?}",
            listed.map(|l| l.len()),
            start.elapsed()
        );
        let raw = super::apart(|| {
            UserNotificationListener::Current()
                .and_then(|l| l.GetNotificationsAsync(NotificationKinds::Toast))
                .and_then(|a| a.join())
                .and_then(|l| l.Size())
                .ok()
        });
        println!("Windows reports {:?}", raw.flatten());
    }

    #[test]
    fn ages_read_shortly() {
        let minute = 600_000_000;
        let age = |m: i64| super::age(0, m * minute);
        assert_eq!(age(0), "now");
        assert_eq!(age(59), "59 min");
        assert_eq!(age(60), "1 h");
        assert_eq!(age(2880), "2 d");
        assert_eq!(super::age(minute, 0), "now");
    }
}
