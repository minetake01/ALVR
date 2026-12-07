//! Registers `tools::TOOLS` with the Meta XR Operator API layer through the
//! `XR_METAX1_agentic_external_tool` extension (header: metax1_agentic_external_tool.h).
//!
//! Callbacks are requested on the application main thread. When the runtime honors that, the
//! tool runs inline against the harness installed with `install_main_thread_harness`. Calls that
//! arrive on another thread are queued and answered by the render loop in `ToolQueue::serve`.

use crate::{harness::Harness, tools};
use alvr_common::{info, warn};
use openxr as xr;
use serde_json::Value;
use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
    rc::Rc,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

pub const EXTENSION_NAME: &str = "XR_METAX1_agentic_external_tool";
const OPERATOR_LAYER_NAME: &CStr = c"XR_APILAYER_METAX_operator";

/// The extension is provided by the operator API layer, so it is listed only when enumerating
/// that layer's extensions (the runtime's list does not include it).
pub fn operator_layer_provides_tools(entry: &xr::Entry) -> bool {
    let enumerate = entry.fp().enumerate_instance_extension_properties;
    let layer = OPERATOR_LAYER_NAME.as_ptr();
    let mut count = 0;
    if unsafe { enumerate(layer, 0, &mut count, std::ptr::null_mut()) } != xr::sys::Result::SUCCESS
    {
        return false;
    }
    let mut props = vec![
        xr::sys::ExtensionProperties {
            ty: xr::sys::ExtensionProperties::TYPE,
            next: std::ptr::null_mut(),
            extension_name: [0; xr::sys::MAX_EXTENSION_NAME_SIZE],
            extension_version: 0,
        };
        count as usize
    ];
    if unsafe { enumerate(layer, count, &mut count, props.as_mut_ptr()) }
        != xr::sys::Result::SUCCESS
    {
        return false;
    }
    props.iter().any(|p| {
        unsafe { CStr::from_ptr(p.extension_name.as_ptr()) }.to_bytes() == EXTENSION_NAME.as_bytes()
    })
}

const TYPE_PARAMETER: i32 = 1_000_679_000;
const TYPE_REGISTER_INFO: i32 = 1_000_679_001;
const PARAM_TYPE_STRING: i32 = 1;
const PARAM_TYPE_NUMBER: i32 = 2;
const CALLBACK_APPLICATION_MAIN_THREAD: u64 = 0x1;

#[repr(C)]
struct ToolParameter {
    ty: i32,
    next: *const c_void,
    param_name: [c_char; 64],
    param_description: [c_char; 1024],
    param_type: i32,
    is_required: u32,
    array_item_type: i32,
    object_properties: [c_char; 4096],
}

type ToolCallback = unsafe extern "system" fn(
    result_buffer: *mut c_char,
    result_capacity: u32,
    result_count: *mut u32,
    parameters: *const c_char,
    user_data: *mut c_void,
) -> xr::sys::Result;

#[repr(C)]
struct RegisterInfo {
    ty: i32,
    next: *const c_void,
    tool_name: [c_char; 64],
    tool_description: [c_char; 1024],
    tool_parameter_count: u32,
    tool_parameters: *const ToolParameter,
    tool_callback: ToolCallback,
    tool_callback_info_flags: u64,
    tool_user_data: *mut c_void,
}

type RegisterFn =
    unsafe extern "system" fn(xr::sys::Instance, *const RegisterInfo) -> xr::sys::Result;

fn copy_str<const N: usize>(dst: &mut [c_char; N], src: &str) {
    let bytes = src.as_bytes();
    let len = bytes.len().min(N - 1);
    for (d, s) in dst.iter_mut().zip(&bytes[..len]) {
        *d = *s as c_char;
    }
    dst[len] = 0;
}

thread_local! {
    static MAIN_THREAD_HARNESS: RefCell<Option<Rc<RefCell<Harness>>>> = const { RefCell::new(None) };
}

/// Lets tool callbacks that the runtime invokes on this thread run without the queue.
pub fn install_main_thread_harness(harness: Rc<RefCell<Harness>>) {
    MAIN_THREAD_HARNESS.with(|h| *h.borrow_mut() = Some(harness));
}

fn run_inline(tool: &str, params: &Value) -> Option<String> {
    MAIN_THREAD_HARNESS.with(|h| {
        let h = h.borrow();
        let mut harness = h.as_ref()?.try_borrow_mut().ok()?;
        Some(tools::call(&mut harness, tool, params).to_string())
    })
}

struct Request {
    tool: &'static str,
    params: Value,
    reply: Sender<String>,
}

/// Per-tool callback context. Keeps the last computed result so the two-call idiom
/// (size query, then fill) runs the tool once.
struct ToolContext {
    name: &'static str,
    requests: Sender<Request>,
    pending_result: Mutex<Option<(String, Vec<u8>)>>,
}

pub struct ToolQueue {
    requests: Receiver<Request>,
    // Keeps callback contexts alive for the lifetime of the instance.
    _contexts: Vec<Arc<ToolContext>>,
}

impl ToolQueue {
    /// Answers queued tool calls. Call once per frame from the render loop.
    pub fn serve(&self, harness: &RefCell<Harness>) {
        while let Ok(request) = self.requests.try_recv() {
            let result = tools::call(&mut harness.borrow_mut(), request.tool, &request.params);
            request.reply.send(result.to_string()).ok();
        }
    }
}

unsafe extern "system" fn tool_callback(
    result_buffer: *mut c_char,
    result_capacity: u32,
    result_count: *mut u32,
    parameters: *const c_char,
    user_data: *mut c_void,
) -> xr::sys::Result {
    let ctx = unsafe { &*(user_data as *const ToolContext) };
    let params_str = if parameters.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(parameters) }
            .to_string_lossy()
            .into_owned()
    };

    let mut pending = ctx.pending_result.lock().unwrap();
    let result = match pending.take() {
        Some((params, result)) if params == params_str => result,
        _ => {
            let params = serde_json::from_str(&params_str).unwrap_or(Value::Null);
            let text = if let Some(text) = run_inline(ctx.name, &params) {
                text
            } else if let (reply_tx, reply_rx) = mpsc::channel()
                && ctx
                    .requests
                    .send(Request {
                        tool: ctx.name,
                        params,
                        reply: reply_tx,
                    })
                    .is_ok()
            {
                reply_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|_| r#"{"error":"harness render loop not responding"}"#.into())
            } else {
                r#"{"error":"harness stopped"}"#.into()
            };
            let mut bytes = text.into_bytes();
            bytes.push(0);
            bytes
        }
    };

    let required = result.len() as u32;
    unsafe { *result_count = required };
    if result_capacity == 0 || result_buffer.is_null() {
        *pending = Some((params_str, result));
        return xr::sys::Result::SUCCESS;
    }
    if result_capacity < required {
        *pending = Some((params_str, result));
        return xr::sys::Result::ERROR_SIZE_INSUFFICIENT;
    }
    unsafe { std::ptr::copy_nonoverlapping(result.as_ptr().cast(), result_buffer, result.len()) };
    xr::sys::Result::SUCCESS
}

/// Registers every harness tool. Returns `None` when the operator layer is not loaded.
pub fn register(instance: &xr::Instance) -> Option<ToolQueue> {
    let mut function = None;
    let name = c"xrAgenticRegisterExternalToolMETAX1";
    let res = unsafe {
        (instance.entry().fp().get_instance_proc_addr)(
            instance.as_raw(),
            name.as_ptr(),
            &mut function,
        )
    };
    let Some(function) = function.filter(|_| res == xr::sys::Result::SUCCESS) else {
        warn!("Meta XR Operator not loaded ({res:?}); harness tools are not registered");
        return None;
    };
    let register_fn: RegisterFn = unsafe { std::mem::transmute(function) };

    let (tx, rx) = mpsc::channel();
    let mut contexts = vec![];
    for tool in tools::TOOLS {
        let ctx = Arc::new(ToolContext {
            name: tool.name,
            requests: tx.clone(),
            pending_result: Mutex::new(None),
        });

        let params: Vec<ToolParameter> = tool
            .params
            .iter()
            .map(|p| {
                let mut param = ToolParameter {
                    ty: TYPE_PARAMETER,
                    next: std::ptr::null(),
                    param_name: [0; 64],
                    param_description: [0; 1024],
                    param_type: match p.kind {
                        tools::ParamKind::String => PARAM_TYPE_STRING,
                        tools::ParamKind::Number => PARAM_TYPE_NUMBER,
                    },
                    is_required: p.required as u32,
                    array_item_type: 0,
                    object_properties: [0; 4096],
                };
                copy_str(&mut param.param_name, p.name);
                copy_str(&mut param.param_description, p.description);
                param
            })
            .collect();

        let mut info = RegisterInfo {
            ty: TYPE_REGISTER_INFO,
            next: std::ptr::null(),
            tool_name: [0; 64],
            tool_description: [0; 1024],
            tool_parameter_count: params.len() as u32,
            tool_parameters: params.as_ptr(),
            tool_callback,
            tool_callback_info_flags: CALLBACK_APPLICATION_MAIN_THREAD,
            tool_user_data: Arc::as_ptr(&ctx) as *mut c_void,
        };
        copy_str(&mut info.tool_name, tool.name);
        copy_str(&mut info.tool_description, tool.description);

        let res = unsafe { register_fn(instance.as_raw(), &info) };
        if res == xr::sys::Result::SUCCESS {
            info!("Registered agent tool {}", tool.name);
        } else {
            warn!("Failed to register agent tool {}: {res:?}", tool.name);
        }
        contexts.push(ctx);
    }

    Some(ToolQueue {
        requests: rx,
        _contexts: contexts,
    })
}
