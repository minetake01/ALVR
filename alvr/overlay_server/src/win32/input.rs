use crate::traits::InputInjector;
use alvr_common::anyhow::Result;
use alvr_overlay_protocol::{
    ImeCandidateState, MouseButton, OverlayKeyEvent, OverlayPointerEvent,
};
use windows::Win32::UI::{
    Input::{
        Ime::{
            CANDIDATELIST, GCS_COMPSTR, GCS_CURSORPOS, ImmGetCandidateListW,
            ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
            NI_CLOSECANDIDATE, NI_COMPOSITIONSTR, NI_SELECTCANDIDATESTR, NOTIFY_IME_INDEX,
            CPS_CANCEL, CPS_COMPLETE,
        },
        KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
            KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
            MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP,
            MOUSEINPUT, SendInput, VIRTUAL_KEY,
        },
    },
    WindowsAndMessaging::{
        GetForegroundWindow, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    },
};

const XBUTTON1: u32 = 0x0001;
const XBUTTON2: u32 = 0x0002;
const WHEEL_DELTA: f32 = 120.0;

pub struct Win32InputInjector {
    last_ime_state: ImeCandidateState,
}

impl Default for Win32InputInjector {
    fn default() -> Self {
        Self::new()
    }
}

impl Win32InputInjector {
    pub fn new() -> Self {
        Self {
            last_ime_state: ImeCandidateState::default(),
        }
    }
}

fn uv_to_virtual_desktop_abs(uv_x: f32, uv_y: f32, target_rect: (i32, i32, u32, u32)) -> (i32, i32) {
    let (rx, ry, rw, rh) = target_rect;
    let px = rx as f32 + uv_x.clamp(0.0, 1.0) * (rw.saturating_sub(1) as f32);
    let py = ry as f32 + uv_y.clamp(0.0, 1.0) * (rh.saturating_sub(1) as f32);

    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as f32;
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as f32;
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1) as f32;
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1) as f32;

    let norm_x = (((px - vx) / (vw - 1.0).max(1.0)) * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;
    let norm_y = (((py - vy) / (vh - 1.0).max(1.0)) * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;

    (norm_x, norm_y)
}

fn send_inputs(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

impl InputInjector for Win32InputInjector {
    fn inject_pointer(
        &mut self,
        event: OverlayPointerEvent,
        target_desktop_rect: (i32, i32, u32, u32),
    ) -> Result<()> {
        match event {
            OverlayPointerEvent::Move { uv, .. } => {
                let (dx, dy) = uv_to_virtual_desktop_abs(uv.x, uv.y, target_desktop_rect);
                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                send_inputs(&[input]);
            }
            OverlayPointerEvent::Button {
                uv,
                button,
                pressed,
                ..
            } => {
                let (dx, dy) = uv_to_virtual_desktop_abs(uv.x, uv.y, target_desktop_rect);
                let (btn_flag, mouse_data): (MOUSE_EVENT_FLAGS, u32) = match (button, pressed) {
                    (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                    (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
                    (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                    (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
                    (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                    (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                    (MouseButton::Back, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
                    (MouseButton::Back, false) => (MOUSEEVENTF_XUP, XBUTTON1),
                    (MouseButton::Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
                    (MouseButton::Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2),
                };

                let inputs = [
                    INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx,
                                dy,
                                mouseData: 0,
                                dwFlags: MOUSEEVENTF_MOVE
                                    | MOUSEEVENTF_ABSOLUTE
                                    | MOUSEEVENTF_VIRTUALDESK,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    },
                    INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx,
                                dy,
                                mouseData: mouse_data,
                                dwFlags: btn_flag,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    },
                ];
                send_inputs(&inputs);
            }
            OverlayPointerEvent::Scroll {
                uv,
                delta_x,
                delta_y,
                ..
            } => {
                let (dx, dy) = uv_to_virtual_desktop_abs(uv.x, uv.y, target_desktop_rect);
                let mut inputs = vec![INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                }];

                if delta_y.abs() > 1e-4 {
                    let wheel = (delta_y * WHEEL_DELTA).round() as i32;
                    inputs.push(INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: 0,
                                dy: 0,
                                mouseData: wheel as u32,
                                dwFlags: MOUSEEVENTF_WHEEL,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    });
                }
                if delta_x.abs() > 1e-4 {
                    let hwheel = (delta_x * WHEEL_DELTA).round() as i32;
                    inputs.push(INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: 0,
                                dy: 0,
                                mouseData: hwheel as u32,
                                dwFlags: MOUSEEVENTF_HWHEEL,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    });
                }
                send_inputs(&inputs);
            }
        }
        Ok(())
    }

    fn inject_key(&mut self, event: OverlayKeyEvent) -> Result<()> {
        match event {
            OverlayKeyEvent::VirtualKey { vk, pressed } => {
                let flags = if pressed {
                    KEYBD_EVENT_FLAGS(0)
                } else {
                    KEYEVENTF_KEYUP
                };
                let input = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(vk),
                            wScan: 0,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                send_inputs(&[input]);
            }
            OverlayKeyEvent::UnicodeChar(ch) => {
                let mut utf16 = [0u16; 2];
                let encoded = ch.encode_utf16(&mut utf16);
                let mut inputs = Vec::with_capacity(encoded.len() * 2);
                for &unit in encoded.iter() {
                    inputs.push(INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0),
                                wScan: unit,
                                dwFlags: KEYEVENTF_UNICODE,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    });
                    inputs.push(INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0),
                                wScan: unit,
                                dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    });
                }
                send_inputs(&inputs);
            }
            OverlayKeyEvent::Text(text) => {
                for ch in text.chars() {
                    self.inject_key(OverlayKeyEvent::UnicodeChar(ch))?;
                }
            }
        }
        Ok(())
    }

    fn poll_ime_state(&mut self) -> Option<ImeCandidateState> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        let himc = unsafe { ImmGetContext(hwnd) };
        if himc.0.is_null() {
            return None;
        }

        let comp_bytes = unsafe { ImmGetCompositionStringW(himc, GCS_COMPSTR, None, 0) };
        let composition = if comp_bytes > 0 {
            let mut buf = vec![0u16; (comp_bytes as usize) / 2];
            unsafe {
                ImmGetCompositionStringW(
                    himc,
                    GCS_COMPSTR,
                    Some(buf.as_mut_ptr().cast()),
                    comp_bytes as u32,
                );
            }
            String::from_utf16_lossy(&buf)
        } else {
            String::new()
        };

        let cursor_pos =
            unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) }.max(0) as u32;

        let mut candidates = Vec::new();
        let mut selected_index = 0u32;
        let cand_bytes = unsafe { ImmGetCandidateListW(himc, 0, None, 0) };
        if cand_bytes >= std::mem::size_of::<CANDIDATELIST>() as u32 {
            let mut buf = vec![0u8; cand_bytes as usize];
            let written = unsafe {
                ImmGetCandidateListW(himc, 0, Some(buf.as_mut_ptr().cast()), cand_bytes)
            };
            if written >= std::mem::size_of::<CANDIDATELIST>() as u32 {
                let list = unsafe { &*(buf.as_ptr().cast::<CANDIDATELIST>()) };
                selected_index = list.dwSelection;
                let count = list.dwCount.min(16) as usize;
                let offsets_ptr = std::ptr::addr_of!(list.dwOffset) as *const u32;
                for i in 0..count {
                    let off = unsafe { *offsets_ptr.add(i) } as usize;
                    if off < buf.len() {
                        let slice = &buf[off..];
                        let u16_len = slice.len() / 2;
                        let mut units = Vec::with_capacity(u16_len);
                        for chunk in slice.chunks_exact(2) {
                            let val = u16::from_le_bytes([chunk[0], chunk[1]]);
                            if val == 0 {
                                break;
                            }
                            units.push(val);
                        }
                        candidates.push(String::from_utf16_lossy(&units));
                    }
                }
            }
        }

        unsafe {
            let _ = ImmReleaseContext(hwnd, himc);
        }

        let state = ImeCandidateState {
            is_open: !composition.is_empty() || !candidates.is_empty(),
            composition,
            cursor_pos,
            candidates,
            selected_index,
        };

        if state != self.last_ime_state {
            self.last_ime_state = state.clone();
            Some(state)
        } else {
            None
        }
    }

    fn apply_ime_action(&mut self, select_candidate: Option<u32>, commit: bool, cancel: bool) {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return;
        }
        let himc = unsafe { ImmGetContext(hwnd) };
        if himc.0.is_null() {
            return;
        }
        unsafe {
            if let Some(idx) = select_candidate {
                let _ = ImmNotifyIME(himc, NI_SELECTCANDIDATESTR, NOTIFY_IME_INDEX(0), idx);
            }
            if commit {
                let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
                let _ = ImmNotifyIME(himc, NI_CLOSECANDIDATE, NOTIFY_IME_INDEX(0), 0);
            } else if cancel {
                let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
                let _ = ImmNotifyIME(himc, NI_CLOSECANDIDATE, NOTIFY_IME_INDEX(0), 0);
            }
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }
}
