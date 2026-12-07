use std::time::Duration;

use idevice::provider::IdeviceProvider;
use idevice::services::heartbeat::HeartbeatClient;
use idevice::{IdeviceError, IdeviceService};
use tokio::time::{timeout, timeout_at, Instant};

use crate::{push_log, runner_lookup::idevice_failure};

pub async fn start(
    provider: &dyn IdeviceProvider,
    deadline: Instant,
) -> Result<(HeartbeatClient, u64), String> {
    push_log("heartbeat connecting transport=TCP");
    let mut client = timeout_at(deadline, HeartbeatClient::connect(provider))
        .await
        .unwrap_or(Err(IdeviceError::Timeout))
        .map_err(|err| idevice_failure("heartbeat_connect", &err))?;
    let interval = timeout_at(deadline, exchange(&mut client, 20))
        .await
        .map_err(|_| idevice_failure("heartbeat_start", &IdeviceError::Timeout))??;
    push_log("heartbeat active exchange=Marco/Polo");
    Ok((client, interval))
}

pub async fn keep_alive(mut client: HeartbeatClient, mut interval: u64) -> Result<(), String> {
    loop {
        // Use the advertised interval with a small grace period and a bounded wait.
        interval = exchange(&mut client, interval.clamp(1, 60) + 5).await?;
        push_log("heartbeat alive exchange=Marco/Polo");
    }
}

async fn exchange(client: &mut HeartbeatClient, wait_secs: u64) -> Result<u64, String> {
    let interval = client
        .get_marco(wait_secs)
        .await
        .map_err(|err| idevice_failure("heartbeat_read", &err))?;
    timeout(Duration::from_secs(5), client.send_polo())
        .await
        .unwrap_or(Err(IdeviceError::Timeout))
        .map_err(|err| idevice_failure("heartbeat_send", &err))?;
    Ok(interval)
}

#[cfg(test)]
mod tests {
    use super::*;
    use idevice::Idevice;
    use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};

    async fn send_marco_and_expect_polo(socket: &mut DuplexStream) {
        let marco = plist::Value::Dictionary(plist::Dictionary::from_iter([
            ("Command".to_owned(), plist::Value::String("Marco".to_owned())),
            ("Interval".to_owned(), plist::Value::Integer(10u64.into())),
        ]));
        let mut bytes = Vec::new();
        marco.to_writer_xml(&mut bytes).unwrap();
        socket.write_u32(bytes.len() as u32).await.unwrap();
        socket.write_all(&bytes).await.unwrap();
        let len = socket.read_u32().await.unwrap() as usize;
        let mut bytes = vec![0; len];
        socket.read_exact(&mut bytes).await.unwrap();
        let reply: plist::Dictionary = plist::from_bytes(&bytes).unwrap();
        assert_eq!(reply.get("Command").and_then(plist::Value::as_string), Some("Polo"));
    }

    #[tokio::test]
    async fn answers_first_and_followup_marcos_on_same_socket() {
        let (socket, mut peer) = duplex(1024);
        let client = HeartbeatClient::new(Idevice::new(Box::new(socket), "test"));
        let run = async {
            let mut client = client;
            let interval = exchange(&mut client, 1).await.unwrap();
            assert_eq!(interval, 10);
            keep_alive(client, interval).await
        };
        let device = async move {
            send_marco_and_expect_polo(&mut peer).await;
            send_marco_and_expect_polo(&mut peer).await;
        };
        let (result, ()) = timeout(Duration::from_secs(3), async { tokio::join!(run, device) })
            .await
            .expect("both exchanges and closed socket should be observed");
        assert!(result.unwrap_err().starts_with("heartbeat_read type=Socket"));
    }
}
