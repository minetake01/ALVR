use crate::traits::NotificationBackend;
use alvr_common::info;
use alvr_overlay_protocol::HostNotification;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use windows::{
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        NotificationKinds,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Polls Windows toast notifications via WinRT `UserNotificationListener` when permitted by the OS.
///
/// Unpackaged desktop processes or systems where notification access is denied gracefully stay
/// inactive without failing overlay streaming.
pub struct Win32NotificationBackend {
    listener: Option<UserNotificationListener>,
    seen_ids: HashSet<u32>,
    initialized_baseline: bool,
    last_poll: Instant,
}

unsafe impl Send for Win32NotificationBackend {}

impl Default for Win32NotificationBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Win32NotificationBackend {
    pub fn new() -> Self {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }

        let listener = match UserNotificationListener::Current() {
            Ok(l) => match l.GetAccessStatus() {
                Ok(UserNotificationListenerAccessStatus::Allowed) => {
                    info!("Windows toast notification forwarding enabled");
                    Some(l)
                }
                Ok(status) => {
                    info!(
                        "Windows UserNotificationListener access status is {:?}; toast forwarding disabled",
                        status
                    );
                    None
                }
                Err(e) => {
                    info!("Windows UserNotificationListener unavailable: {e}");
                    None
                }
            },
            Err(e) => {
                info!("Windows UserNotificationListener unavailable: {e}");
                None
            }
        };

        Self {
            listener,
            seen_ids: HashSet::new(),
            initialized_baseline: false,
            last_poll: Instant::now() - POLL_INTERVAL,
        }
    }
}

impl NotificationBackend for Win32NotificationBackend {
    fn drain_notifications(&mut self) -> Vec<HostNotification> {
        let Some(listener) = &self.listener else {
            return Vec::new();
        };

        let now = Instant::now();
        if now.saturating_duration_since(self.last_poll) < POLL_INTERVAL {
            return Vec::new();
        }
        self.last_poll = now;

        let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
            return Vec::new();
        };
        let Ok(list) = op.join() else {
            return Vec::new();
        };

        let mut new_notifs = Vec::new();
        let Ok(len) = list.Size() else {
            return Vec::new();
        };

        for i in 0..len {
            let Ok(item) = list.GetAt(i) else {
                continue;
            };
            let Ok(id) = item.Id() else {
                continue;
            };
            if !self.seen_ids.insert(id) {
                continue;
            }
            if !self.initialized_baseline {
                // Skip pre-existing notifications already sitting in Action Center at connect time.
                continue;
            }

            let app_name = item
                .AppInfo()
                .and_then(|info| info.DisplayInfo())
                .and_then(|di| di.DisplayName())
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|_| "Windows".to_owned());

            let mut lines = Vec::new();
            if let Ok(notif) = item.Notification()
                && let Ok(visual) = notif.Visual()
                && let Ok(toast_name) = KnownNotificationBindings::ToastGeneric()
                && let Ok(binding) = visual.GetBinding(&toast_name)
                && let Ok(text_elems) = binding.GetTextElements()
                && let Ok(tlen) = text_elems.Size()
            {
                for t in 0..tlen {
                    if let Ok(elem) = text_elems.GetAt(t)
                        && let Ok(txt) = elem.Text()
                    {
                        let s = txt.to_string_lossy();
                        if !s.is_empty() {
                            lines.push(s);
                        }
                    }
                }
            }

            let title = lines.first().cloned().unwrap_or_default();
            let body = if lines.len() > 1 {
                lines[1..].join(" ")
            } else {
                String::new()
            };

            if !title.is_empty() || !body.is_empty() {
                new_notifs.push(HostNotification {
                    id: id as u64,
                    app_name,
                    title,
                    body,
                });
            }
        }

        self.initialized_baseline = true;
        new_notifs
    }
}
