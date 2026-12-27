use crate::config;
use crate::handlers::handle_message;
use edm_ipc::{AppReply, ExtensionMessage};
use edm_store::Store;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub fn read_message<R: Read>(
    mut reader: R,
) -> io::Result<Option<Result<ExtensionMessage, String>>> {
    let mut len_bytes = [0u8; 4];
    match reader.read_exact(&mut len_bytes) {
        Ok(_) => (),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }

    let len = u32::from_ne_bytes(len_bytes) as usize;
    if len > config::MAX_NMH_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Message too large (>10MB); closing stream to prevent desync",
        ));
    }

    let mut buf = Vec::with_capacity(len.min(64 * 1024));
    reader.take(len as u64).read_to_end(&mut buf)?;
    if buf.len() != len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Truncated NMH message frame",
        ));
    }

    match serde_json::from_slice::<ExtensionMessage>(&buf) {
        Ok(msg) => Ok(Some(Ok(msg))),
        Err(e) => Ok(Some(Err(format!("JSON deserialization failed: {}", e)))),
    }
}

pub fn write_reply<W: Write>(mut writer: W, reply: &AppReply) -> io::Result<()> {
    let json_bytes =
        serde_json::to_vec(reply).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let len = (json_bytes.len() as u32).to_ne_bytes();
    writer.write_all(&len)?;
    writer.write_all(&json_bytes)?;
    writer.flush()?;
    Ok(())
}

pub async fn run_stdio_loop(store: &Arc<Mutex<Store>>, host_start: Instant) {
    let stdin = io::stdin();
    let stdout = io::stdout();

    let mut reader = stdin.lock();
    let mut writer = stdout.lock();

    tracing::info!(
        "NMH ready for length-prefixed stdin/stdout messages (init elapsed: {:?})",
        host_start.elapsed()
    );

    loop {
        match read_message(&mut reader) {
            Ok(Some(Ok(msg))) => {
                let msg_start = Instant::now();
                let reply = handle_message(msg, store).await;
                if let Err(e) = write_reply(&mut writer, &reply) {
                    tracing::error!("Failed to write reply: {:?}", e);
                    break;
                }
                tracing::info!("Processed and replied in {:?}", msg_start.elapsed());
            }
            Ok(Some(Err(parse_err))) => {
                tracing::warn!("Malformed message received: {}", parse_err);
                let reply = AppReply::Error {
                    message: format!("Malformed message: {}", parse_err),
                };
                if let Err(e) = write_reply(&mut writer, &reply) {
                    tracing::error!("Failed to write error reply: {:?}", e);
                    break;
                }
            }
            Ok(None) => {
                tracing::info!("NMH stdin closed (EOF). Exiting cleanly.");
                break;
            }
            Err(io_err) => {
                tracing::error!("NMH framing/IO error: {}. Closing stdio loop.", io_err);
                let reply = AppReply::Error {
                    message: format!("Framing error: {}", io_err),
                };
                let _ = write_reply(&mut writer, &reply);
                break;
            }
        }
    }

    tracing::info!("NMH stdin closed (EOF). Exiting cleanly.");
}
