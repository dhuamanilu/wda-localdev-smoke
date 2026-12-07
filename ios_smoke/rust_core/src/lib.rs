use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::net::{IpAddr, Ipv4Addr};
use std::os::raw::c_char;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use idevice::{
    pairing_file::PairingFile,
    provider::{IdeviceProvider, TcpProvider},
    services::{
        dvt::xctest::{listener::XCUITestListener, XCUITestService},
        installation_proxy::InstallationProxyClient,
        wda::WdaClient,
    },
    IdeviceError, IdeviceService,
};
use serde::Serialize;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::time::{timeout_at, Instant};

mod runner_lookup;

const MAX_LOGS: usize = 120;
const DEVICE_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 7, 0, 1));
const SMOKE_WINDOW: Duration = Duration::from_secs(90);

struct SmokeListener;
impl XCUITestListener for SmokeListener {}

#[derive(Debug, Default)]
struct SessionState {
    state: String,
    error: Option<String>,
    logs: VecDeque<String>,
    stop_tx: Option<oneshot::Sender<()>>,
    running: bool,
}

#[derive(Serialize)]
struct Snapshot {
    state: String,
    error: Option<String>,
    logs: Vec<String>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static STATE: OnceLock<Mutex<SessionState>> = OnceLock::new();

fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("radar-wda-core")
            .build()
            .expect("failed to build tokio runtime")
    })
}

fn state_lock() -> &'static Mutex<SessionState> {
    STATE.get_or_init(|| {
        Mutex::new(SessionState {
            state: "idle".to_string(),
            ..SessionState::default()
        })
    })
}

fn push_log(msg: impl Into<String>) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() % 86_400)
        .unwrap_or(0);
    let h = ts / 3600;
    let m = (ts % 3600) / 60;
    let s = ts % 60;
    let line = format!("[{h:02}:{m:02}:{s:02}Z] {}", msg.into());
    if let Ok(mut guard) = state_lock().lock() {
        if guard.logs.len() >= MAX_LOGS {
            guard.logs.pop_front();
        }
        guard.logs.push_back(line);
    }
}

fn set_error(err: impl Into<String>) {
    let msg = err.into();
    push_log(format!("ERROR: {msg}"));
    if let Ok(mut guard) = state_lock().lock() {
        guard.state = "error".to_string();
        guard.error = Some(msg);
        guard.running = false;
        guard.stop_tx = None;
    }
}

unsafe fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    CStr::from_ptr(ptr).to_str().ok().map(|s| s.trim().to_string())
}

#[no_mangle]
pub unsafe extern "C" fn radar_wda_start(
    pairing_path: *const c_char,
    runner_bundle_id: *const c_char,
    timeout_secs: u32,
) -> i32 {
    let Some(pairing_path) = cstr_to_string(pairing_path).filter(|s| !s.is_empty()) else {
        return -1;
    };
    let Some(runner_bundle_id) = cstr_to_string(runner_bundle_id).filter(|s| !s.is_empty()) else {
        return -3;
    };
    if runner_bundle_id.len() > 255
        || !runner_bundle_id.split('.').any(|part| part == "xctrunner")
        || !runner_bundle_id.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'_'
        })
    {
        return -4;
    }

    let (stop_tx, stop_rx) = oneshot::channel();
    {
        let Ok(mut guard) = state_lock().lock() else {
            return -5;
        };
        if guard.running {
            return -6;
        }
        guard.running = true;
        guard.state = "starting".to_string();
        guard.error = None;
        guard.stop_tx = Some(stop_tx);
    }

    let timeout = Duration::from_secs(timeout_secs.clamp(10, 120) as u64);
    push_log(format!(
        "Iniciando comprobación local de WDA ({} s)",
        timeout.as_secs()
    ));

    runtime().spawn(async move {
        if let Err(err) = run_wda_session(pairing_path, runner_bundle_id, timeout, stop_rx).await {
            set_error(err);
        }
    });

    0
}

async fn run_wda_session(
    pairing_path: String,
    runner_bundle_id: String,
    timeout: Duration,
    mut stop_rx: oneshot::Receiver<()>,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    push_log("Leyendo archivo .mobiledevicepairing...");
    let pairing_file = PairingFile::read_from_file(&pairing_path)
        .map_err(|_| "No se pudo leer el emparejamiento (pairing_invalid)".to_owned())?;

    let provider: Arc<dyn IdeviceProvider> = Arc::new(TcpProvider {
        addr: DEVICE_IP,
        scope_id: None,
        pairing_file,
        label: "radar-wda-smoke".to_string(),
    });

    let wda = WdaClient::new(provider.as_ref()).with_timeout(Duration::from_secs(2));
    let prepare = async {
        if wda.status().await.is_ok() {
            return Err("Ya hay un servicio WDA en el puerto 8100 (active_wda)".to_owned());
        }
        push_log("Conectando a installation_proxy mediante LocalDevVPN...");
        let proxy = timeout_at(deadline, InstallationProxyClient::connect(provider.as_ref()))
            .await
            .unwrap_or(Err(IdeviceError::Timeout))
            .map_err(|err| runner_lookup::idevice_failure("device_connect", &err))?;
        push_log("runner_lookup: enviando Lookup a installation_proxy.");
        let config = timeout_at(deadline, runner_lookup::query(proxy, &runner_bundle_id))
            .await
            .map_err(|_| runner_lookup::idevice_failure("runner_lookup query_failed", &IdeviceError::Timeout))??;
        push_log("runner_lookup: ok Path=present Container=present CFBundleExecutable=present");
        Ok(config)
    };
    let config = tokio::select! {
        _ = &mut stop_rx => {
            mark_stopped();
            return Ok(());
        }
        result = prepare => result?,
    };

    push_log("Runner encontrado. Esperando respuesta de WDA...");
    let service = XCUITestService::new(provider.clone());
    let mut listener = SmokeListener;
    let runner = service.run(config, &mut listener, Some(SMOKE_WINDOW));
    tokio::pin!(runner);

    let ready = tokio::select! {
        _ = &mut stop_rx => {
            mark_stopped();
            return Ok(());
        }
        _ = &mut runner => return Err("La sesión XCTest terminó durante el arranque (xctest_start)".to_owned()),
        result = timeout_at(deadline, wda.wait_until_ready(timeout)) => result,
    };
    match ready {
        Ok(Ok(_)) => push_log("WDA respondió por el túnel del dispositivo."),
        _ => return Err("WDA no respondió antes del límite (wda_timeout)".to_owned()),
    }
    if let Ok(mut guard) = state_lock().lock() {
        guard.state = "running".to_string();
    }

    let clean_exit = tokio::select! {
        _ = stop_rx => true,
        _ = tokio::time::sleep(SMOKE_WINDOW) => true,
        result = &mut runner => result.is_ok(),
    };
    if !clean_exit {
        return Err("La sesión XCTest terminó con error (xctest_end)".to_owned());
    }
    push_log("Fin de la comprobación local.");
    mark_stopped();
    Ok(())
}

fn mark_stopped() {
    if let Ok(mut guard) = state_lock().lock() {
        guard.state = "stopped".to_string();
        guard.running = false;
        guard.stop_tx = None;
    }
}

#[no_mangle]
pub extern "C" fn radar_wda_stop() -> i32 {
    if let Ok(mut guard) = state_lock().lock() {
        if let Some(tx) = guard.stop_tx.take() {
            let _ = tx.send(());
            return 0;
        }
    }
    1
}

#[no_mangle]
pub extern "C" fn radar_wda_snapshot_json() -> *mut c_char {
    let snap = if let Ok(guard) = state_lock().lock() {
        Snapshot {
            state: guard.state.clone(),
            error: guard.error.clone(),
            logs: guard.logs.iter().cloned().collect(),
        }
    } else {
        Snapshot {
            state: "error".to_string(),
            error: Some("mutex poisoned".to_string()),
            logs: Vec::new(),
        }
    };

    let json = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .unwrap_or_else(|_| CString::new("{}").expect("static valid cstring"))
        .into_raw()
}

#[no_mangle]
pub unsafe extern "C" fn radar_wda_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = CString::from_raw(ptr);
    }
}
