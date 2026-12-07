use alvr_packets::{ButtonEntry, ButtonValue};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandSide {
    Left,
    Right,
}

/// Prevents SteamVR / VRChat input leaks and stuck buttons when controller focus enters or leaves
/// an overlay panel.
///
/// ALVR sends only changed button entries (`changed_since_last_sync`), so when a hand starts
/// interacting with an overlay while a button (e.g. trigger or thumbstick) is already non-zero in
/// SteamVR, this state machine emits synthetic zero/release events for that hand before masking
/// subsequent inputs.
#[derive(Default)]
pub struct InputMaskState {
    steamvr_active: [HashMap<u64, ButtonValue>; 2],
    captured: [bool; 2],
}

impl InputMaskState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_captured(&self, hand: HandSide) -> bool {
        self.captured[hand as usize]
    }

    /// Filters outgoing button deltas for SteamVR and returns `(filtered_buttons, capture_changed)`.
    pub fn filter_buttons(
        &mut self,
        incoming: Vec<ButtonEntry>,
        left_captured: bool,
        right_captured: bool,
        classify_hand: impl Fn(u64) -> Option<HandSide>,
    ) -> (Vec<ButtonEntry>, Option<(bool, bool)>) {
        let new_captured = [left_captured, right_captured];
        let capture_changed = (new_captured != self.captured).then_some((left_captured, right_captured));

        let mut outgoing = Vec::with_capacity(incoming.len());

        // Emit synthetic releases for any hand transitioning from uncaptured -> captured.
        for hand_idx in 0..2 {
            if new_captured[hand_idx] && !self.captured[hand_idx] {
                for (path_id, prev_val) in self.steamvr_active[hand_idx].drain() {
                    let release = match prev_val {
                        ButtonValue::Binary(_) => ButtonValue::Binary(false),
                        ButtonValue::Scalar(_) => ButtonValue::Scalar(0.0),
                    };
                    outgoing.push(ButtonEntry {
                        path_id,
                        value: release,
                    });
                }
            }
        }

        self.captured = new_captured;

        for entry in incoming {
            let Some(hand) = classify_hand(entry.path_id) else {
                outgoing.push(entry);
                continue;
            };

            let idx = hand as usize;
            if self.captured[idx] {
                // Masked while interacting with overlay.
                continue;
            }

            let is_active = match entry.value {
                ButtonValue::Binary(b) => b,
                ButtonValue::Scalar(v) => v.abs() > 1e-4,
            };
            if is_active {
                self.steamvr_active[idx].insert(entry.path_id, entry.value);
            } else {
                self.steamvr_active[idx].remove(&entry.path_id);
            }
            outgoing.push(entry);
        }

        (outgoing, capture_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classify(path_id: u64) -> Option<HandSide> {
        match path_id {
            1..=10 => Some(HandSide::Left),
            11..=20 => Some(HandSide::Right),
            _ => None,
        }
    }

    #[test]
    fn emits_synthetic_release_when_entering_overlay_while_button_held() {
        let mut mask = InputMaskState::new();

        // Trigger pressed while playing VRChat (not captured)
        let (out, changed) = mask.filter_buttons(
            vec![
                ButtonEntry {
                    path_id: 11,
                    value: ButtonValue::Binary(true),
                },
                ButtonEntry {
                    path_id: 12,
                    value: ButtonValue::Scalar(0.85),
                },
            ],
            false,
            false,
            classify,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(changed, None);

        // Right hand aims onto overlay -> right-hand held buttons must be released in SteamVR,
        // and new right-hand inputs must be masked while left-hand inputs pass through.
        let (out, changed) = mask.filter_buttons(
            vec![
                ButtonEntry {
                    path_id: 1,
                    value: ButtonValue::Binary(true),
                },
                ButtonEntry {
                    path_id: 13,
                    value: ButtonValue::Binary(true),
                },
            ],
            false,
            true,
            classify,
        );
        assert_eq!(changed, Some((false, true)));
        assert!(out.iter().any(|e| e.path_id == 11 && matches!(e.value, ButtonValue::Binary(false))));
        assert!(out.iter().any(|e| e.path_id == 12 && matches!(e.value, ButtonValue::Scalar(v) if v == 0.0)));
        assert!(out.iter().any(|e| e.path_id == 1 && matches!(e.value, ButtonValue::Binary(true))));
        assert!(!out.iter().any(|e| e.path_id == 13));
    }

    #[test]
    fn leaving_overlay_resumes_forwarding_cleanly() {
        let mut mask = InputMaskState::new();
        let (_, changed) = mask.filter_buttons(vec![], true, false, classify);
        assert_eq!(changed, Some((true, false)));

        let (out, changed) = mask.filter_buttons(
            vec![ButtonEntry {
                path_id: 2,
                value: ButtonValue::Binary(true),
            }],
            false,
            false,
            classify,
        );
        assert_eq!(changed, Some((false, false)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].path_id, 2);
    }
}
