use std::{future::Future, io};

use idevice::services::dvt::xctest::TestConfig;
use idevice::services::installation_proxy::{InstallationProxyClient, InstallationProxyError};
use idevice::IdeviceError;
use plist::{Dictionary, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::{timeout_at, Instant};

use crate::push_log;

const MAX_LOOKUP_BYTES: u32 = 4 * 1024 * 1024;
const QUERY_FAILED: &str = "runner_lookup query_failed";

pub async fn query(
    proxy: InstallationProxyClient,
    runner_bundle_id: &str,
    deadline: Instant,
) -> Result<TestConfig, String> {
    // Match idevice's single, filtered Lookup. Read the reply before its
    // ErrorDetail is discarded by idevice's convenience method.
    let options = Dictionary::from_iter([
        ("ApplicationType".to_owned(), Value::String("Any".to_owned())),
        (
            "BundleIDs".to_owned(),
            Value::Array(vec![Value::String(runner_bundle_id.to_owned())]),
        ),
    ]);
    let request = Value::Dictionary(Dictionary::from_iter([
        ("Command".to_owned(), Value::String("Lookup".to_owned())),
        ("ClientOptions".to_owned(), Value::Dictionary(options)),
    ]));
    let mut frame = vec![0; 4];
    request
        .to_writer_xml(&mut frame)
        .map_err(|err| idevice_failure("runner_lookup lookup_send op=encode", &err.into()))?;
    let request_len = (frame.len() - 4) as u32;
    frame[..4].copy_from_slice(&request_len.to_be_bytes());
    let mut socket = proxy.idevice.get_socket().ok_or_else(|| {
        idevice_failure("runner_lookup lookup_send", &IdeviceError::NoEstablishedConnection)
    })?;
    push_log("runner_lookup lookup_send started");
    lookup_io(deadline, "runner_lookup lookup_send op=write", socket.write_all(&frame)).await?;
    lookup_io(deadline, "runner_lookup lookup_send op=flush", socket.flush()).await?;
    push_log("runner_lookup lookup_send ok");
    push_log("runner_lookup lookup_read started");
    let length = lookup_io(deadline, "runner_lookup lookup_read op=header", socket.read_u32()).await?;
    if length == 0 || length > MAX_LOOKUP_BYTES {
        return Err("runner_lookup lookup_read op=header type=InvalidFrameLength".to_owned());
    }
    let mut body = vec![0; length as usize];
    lookup_io(deadline, "runner_lookup lookup_read op=body", socket.read_exact(&mut body)).await?;
    let response = plist::from_bytes(&body).map_err(|err| {
        idevice_failure("runner_lookup lookup_read op=decode", &err.into())
    })?;
    push_log("runner_lookup lookup_read ok");
    parse_response(&response, runner_bundle_id)
}

async fn lookup_io<T>(
    deadline: Instant,
    stage: &str,
    operation: impl Future<Output = io::Result<T>>,
) -> Result<T, String> {
    timeout_at(deadline, operation)
        .await
        .map_err(|_| idevice_failure(stage, &IdeviceError::Timeout))?
        .map_err(|err| idevice_failure(stage, &IdeviceError::Socket(err)))
}

// Only format static type names and typed numerical codes. The underlying
// messages and plist may contain installation paths or device identifiers.
pub fn idevice_failure(stage: &str, error: &IdeviceError) -> String {
    let error_type = match error {
        IdeviceError::Socket(_) => "Socket",
        IdeviceError::Timeout => "Timeout",
        IdeviceError::Plist(_) => "Plist",
        IdeviceError::UnexpectedResponse(_) => "UnexpectedResponse",
        IdeviceError::UnknownErrorType(_) => "UnknownErrorType",
        IdeviceError::InternalError(_) => "InternalError",
        IdeviceError::GetProhibited => "GetProhibited",
        IdeviceError::InvalidHostID => "InvalidHostID",
        IdeviceError::SessionInactive => "SessionInactive",
        IdeviceError::NoEstablishedConnection => "NoEstablishedConnection",
        IdeviceError::NotFound => "NotFound",
        IdeviceError::ServiceNotFound => "ServiceNotFound",
        IdeviceError::DeviceNotFound => "DeviceNotFound",
        IdeviceError::DeviceLocked => "DeviceLocked",
        IdeviceError::DeveloperModeNotEnabled => "DeveloperModeNotEnabled",
        IdeviceError::MalformedCommand => "MalformedCommand",
        IdeviceError::ApplicationVerificationFailed(_) => "ApplicationVerificationFailed",
        IdeviceError::Rustls(_) => "Rustls",
        IdeviceError::Heartbeat(idevice::HeartbeatError::SleepyTime) => "Heartbeat.SleepyTime",
        IdeviceError::Heartbeat(idevice::HeartbeatError::Timeout) => "Heartbeat.Timeout",
        IdeviceError::Heartbeat(_) => "Heartbeat",
        IdeviceError::TestRunnerDisconnected => "TestRunnerDisconnected",
        IdeviceError::TestRunnerTimeout => "TestRunnerTimeout",
        IdeviceError::XcTestTimeout(_) => "XcTestTimeout",
        IdeviceError::Dvt(_) => "Dvt",
        IdeviceError::InstallationProxy(InstallationProxyError::OperationFailed(_)) => {
            "InstallationProxy.OperationFailed"
        }
        IdeviceError::InstallationProxy(InstallationProxyError::MalformedPackageArchive(_)) => {
            "InstallationProxy.MalformedPackageArchive"
        }
        IdeviceError::InstallationProxy(_) => "InstallationProxy",
        _ => "IdeviceError",
    };
    let mut line = format!(
        "{stage} type={error_type} idevice_code={} sub_code={}",
        error.code(),
        error.sub_code()
    );
    if let IdeviceError::Socket(err) = error {
        line.push_str(&format!(" io_kind={:?}", err.kind()));
        if let Some(code) = err.raw_os_error() {
            line.push_str(&format!(" os_code={code}"));
        } else {
            line.push_str(" os_code=not_reported");
        }
    }
    line
}

fn parse_response(response: &Value, runner_bundle_id: &str) -> Result<TestConfig, String> {
    let response = response
        .as_dictionary()
        .ok_or_else(|| format!("{QUERY_FAILED} type=InvalidResponse"))?;
    if let Some(error) = response.get("Error") {
        return Err(device_failure(response, error));
    }
    let lookup = response
        .get("LookupResult")
        .ok_or_else(|| "runner_lookup lookup_result_missing".to_owned())?
        .as_dictionary()
        .ok_or_else(|| "runner_lookup lookup_result_invalid".to_owned())?;
    if lookup.is_empty() {
        return Err("runner_lookup lookup_result_empty".to_owned());
    }
    let runner = lookup
        .get(runner_bundle_id)
        .ok_or_else(|| "runner_lookup runner_id_missing".to_owned())?
        .as_dictionary()
        .ok_or_else(|| "runner_lookup runner_entry_invalid".to_owned())?;
    let field = |name| runner.get(name).and_then(Value::as_string).filter(|s| !s.is_empty());
    let presence = |value: Option<&str>| if value.is_some() { "present" } else { "missing" };
    let path = field("Path");
    let container = field("Container");
    let executable = field("CFBundleExecutable");
    let (Some(path), Some(container), Some(executable)) = (path, container, executable) else {
        return Err(format!(
            "runner_lookup required_fields_missing Path={} Container={} CFBundleExecutable={}",
            presence(path),
            presence(container),
            presence(executable)
        ));
    };
    if !executable.ends_with("-Runner") {
        return Err("runner_lookup runner_executable_invalid Path=present Container=present CFBundleExecutable=present".to_owned());
    }
    Ok(TestConfig {
        runner_bundle_id: runner_bundle_id.to_owned(),
        runner_app_path: path.to_owned(),
        runner_app_container: container.to_owned(),
        runner_bundle_executable: executable.to_owned(),
        target_bundle_id: None,
        target_app_path: None,
        target_app_env: None,
        target_app_args: None,
        tests_to_run: None,
        tests_to_skip: None,
        runner_env: None,
        runner_args: None,
    })
}

fn device_failure(response: &Dictionary, error: &Value) -> String {
    let name = error.as_string().or_else(|| response.get("ErrorString").and_then(Value::as_string));
    let error_type = match name {
        Some(name @ ("LookupFailed" | "NotEntitled" | "GetProhibited" | "InvalidArgument"
            | "MissingCommand" | "UnknownCommand" | "InternalError" | "DeviceLocked"
            | "ApplicationVerificationFailed" | "MissingBundleIdentifier" | "MissingBundlePath"
            | "MissingBundleExecutable" | "MissingContainer" | "MissingContainerPath"
            | "MissingApplicationIdentifier" | "MissingAttributeValue" | "DictCreationFailed")) => name,
        _ if error.as_signed_integer().is_some() || error.as_unsigned_integer().is_some() => {
            "NumericDeviceError"
        }
        _ => "UnknownDeviceError",
    };
    let code = response
        .get("ErrorDetail")
        .and_then(error_code)
        .or_else(|| response.get("ErrorCode").and_then(error_code))
        .or_else(|| error_code(error))
        .map_or_else(|| "not_reported".to_owned(), |code| format!("0x{code:08x}"));
    format!("{QUERY_FAILED} type={error_type} device_code={code}")
}

fn error_code(value: &Value) -> Option<u32> {
    value
        .as_signed_integer()
        .and_then(|number| i32::try_from(number).ok())
        .map(|number| number as u32)
        .or_else(|| value.as_unsigned_integer().and_then(|number| u32::try_from(number).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const RUNNER_ID: &str = "com.example.test.xctrunner";

    fn reply(lookup: Value) -> Value {
        Value::Dictionary(Dictionary::from_iter([("LookupResult".to_owned(), lookup)]))
    }

    fn runner_reply(fields: Dictionary) -> Value {
        reply(Value::Dictionary(Dictionary::from_iter([(
            RUNNER_ID.to_owned(),
            Value::Dictionary(fields),
        )])))
    }

    #[test]
    fn distinguishes_lookup_shapes_without_logging_other_ids() {
        assert_eq!(
            parse_response(&Value::Dictionary(Dictionary::new()), RUNNER_ID).unwrap_err(),
            "runner_lookup lookup_result_missing"
        );
        assert_eq!(
            parse_response(&reply(Value::Boolean(false)), RUNNER_ID).unwrap_err(),
            "runner_lookup lookup_result_invalid"
        );
        assert_eq!(
            parse_response(&reply(Value::Dictionary(Dictionary::new())), RUNNER_ID).unwrap_err(),
            "runner_lookup lookup_result_empty"
        );
        let unrelated = Dictionary::from_iter([("private.other.id".to_owned(), Value::Boolean(true))]);
        assert_eq!(
            parse_response(&reply(Value::Dictionary(unrelated)), RUNNER_ID).unwrap_err(),
            "runner_lookup runner_id_missing"
        );
    }

    #[test]
    fn preserves_native_error_code_and_only_known_type_names() {
        let mut response = Dictionary::from_iter([
            ("Error".to_owned(), Value::String("LookupFailed".to_owned())),
            ("ErrorDetail".to_owned(), Value::Integer(0xe800_0087u64.into())),
            ("ErrorDescription".to_owned(), Value::String("/private/sensitive".to_owned())),
            ("LookupResult".to_owned(), Value::Dictionary(Dictionary::new())),
        ]);
        assert_eq!(
            parse_response(&Value::Dictionary(response.clone()), RUNNER_ID).unwrap_err(),
            "runner_lookup query_failed type=LookupFailed device_code=0xe8000087"
        );
        response.insert("Error".to_owned(), Value::String("private_device_identifier".to_owned()));
        response.insert("ErrorDetail".to_owned(), Value::Integer((-42i64).into()));
        assert_eq!(
            parse_response(&Value::Dictionary(response), RUNNER_ID).unwrap_err(),
            "runner_lookup query_failed type=UnknownDeviceError device_code=0xffffffd6"
        );
    }

    #[test]
    fn preserves_library_type_and_code_but_omits_message() {
        let err = IdeviceError::InstallationProxy(InstallationProxyError::OperationFailed(
            "/private/sensitive".to_owned(),
        ));
        assert_eq!(
            idevice_failure(QUERY_FAILED, &err),
            "runner_lookup query_failed type=InstallationProxy.OperationFailed idevice_code=107 sub_code=1"
        );
    }

    #[tokio::test]
    async fn distinguishes_socket_errors_in_send_and_read() {
        let deadline = Instant::now() + Duration::from_secs(1);
        let (socket, peer) = tokio::io::duplex(1024);
        drop(peer);
        let proxy = InstallationProxyClient::new(idevice::Idevice::new(Box::new(socket), "test"));
        let error = query(proxy, RUNNER_ID, deadline).await.unwrap_err();
        assert!(error.contains("lookup_send op=write type=Socket"));
        assert!(error.contains("io_kind=BrokenPipe os_code=not_reported"));

        let (socket, mut peer) = tokio::io::duplex(1024);
        let proxy = InstallationProxyClient::new(idevice::Idevice::new(Box::new(socket), "test"));
        let device = async move {
            let length = peer.read_u32().await.unwrap() as usize;
            let mut body = vec![0; length];
            peer.read_exact(&mut body).await.unwrap();
        };
        let (result, ()) = tokio::join!(query(proxy, RUNNER_ID, deadline), device);
        let error = result.unwrap_err();
        assert!(error.contains("lookup_read op=header type=Socket"));
        assert!(error.contains("io_kind=UnexpectedEof os_code=not_reported"));
    }

    #[test]
    fn logs_os_code_without_formatting_underlying_error() {
        let error = io::Error::from_raw_os_error(61);
        let expected = format!("io_kind={:?} os_code=61", error.kind());
        let line = idevice_failure("lookup_read", &IdeviceError::Socket(error));
        assert!(line.ends_with(&expected));

        let error = io::Error::new(io::ErrorKind::ConnectionReset, "/private/sensitive");
        let line = idevice_failure("lookup_read", &IdeviceError::Socket(error));
        assert!(line.ends_with("io_kind=ConnectionReset os_code=not_reported"));
        assert!(!line.contains("/private"));
    }

    #[test]
    fn distinguishes_xctest_timeout_and_disconnect() {
        assert_eq!(
            idevice_failure("xctest_end", &IdeviceError::TestRunnerDisconnected),
            "xctest_end type=TestRunnerDisconnected idevice_code=206 sub_code=0"
        );
        assert_eq!(
            idevice_failure("xctest_end", &IdeviceError::XcTestTimeout(12.0)),
            "xctest_end type=XcTestTimeout idevice_code=207 sub_code=0"
        );
    }

    #[test]
    fn records_only_presence_of_required_fields() {
        let fields = Dictionary::from_iter([
            ("Path".to_owned(), Value::String("/private/app".to_owned())),
            ("CFBundleExecutable".to_owned(), Value::String(String::new())),
        ]);
        assert_eq!(
            parse_response(&runner_reply(fields), RUNNER_ID).unwrap_err(),
            "runner_lookup required_fields_missing Path=present Container=missing CFBundleExecutable=missing"
        );
    }

    #[test]
    fn preserves_runner_validation_and_builds_a_config_without_a_target_app() {
        let mut fields = Dictionary::from_iter([
            ("Path".to_owned(), Value::String("/private/app".to_owned())),
            ("Container".to_owned(), Value::String("/private/container".to_owned())),
            ("CFBundleExecutable".to_owned(), Value::String("unknown".to_owned())),
        ]);
        assert_eq!(
            parse_response(&runner_reply(fields.clone()), RUNNER_ID).unwrap_err(),
            "runner_lookup runner_executable_invalid Path=present Container=present CFBundleExecutable=present"
        );
        fields.insert("CFBundleExecutable".to_owned(), Value::String("Wda-Runner".to_owned()));
        let config = parse_response(&runner_reply(fields), RUNNER_ID).unwrap();
        assert_eq!(config.runner_bundle_id, RUNNER_ID);
        assert_eq!(config.runner_app_path, "/private/app");
        assert_eq!(config.runner_app_container, "/private/container");
        assert_eq!(config.runner_bundle_executable, "Wda-Runner");
        assert!(config.target_bundle_id.is_none());
    }
}
