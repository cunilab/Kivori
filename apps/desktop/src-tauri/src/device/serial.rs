//! Production USB-serial transport (research R-5).
//!
//! A blocking `serialport` handle behind the hardware-neutral [`SerialLink`] boundary, plus VID/PID
//! port enumeration. The background device thread drives it. Real-device behaviour (Windows control
//! lines, throughput, reconnect timing) is validated manually — there is no hardware in host CI, so
//! nothing here is exercised end-to-end by automated tests.

use crate::device::discovery::PortCandidate;
use crate::device::transport::SerialLink;
use std::io::{Read, Write};
use std::time::Duration;

/// Nominal baud (USB Serial/JTAG ignores the rate, but the API requires one).
const BAUD: u32 = 115_200;

/// How long one write may wait for room in the OS transmit buffer. The port's own timeout stays
/// zero so reads never block, but on Linux/macOS `serialport` applies that same timeout to writes:
/// a write that finds the CDC-ACM buffer momentarily full then fails at once with `TimedOut`, and
/// the session would drop a healthy link (seen on Ubuntu as a connect/disconnect loop).
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);

/// Whether opening a port failed because the user may not use it (Linux: no udev rule grants them
/// the device). Not "busy" and not "gone": those are retried quietly, this one is shown to the user.
#[must_use]
pub fn is_permission_denied(error: &serialport::Error) -> bool {
    matches!(
        error.kind,
        serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied)
    )
}

/// Enumerates the host's serial ports, mapping USB ports to their VID/PID.
#[must_use]
pub fn enumerate() -> Vec<PortCandidate> {
    enumerate_checked().unwrap_or_default()
}

/// Flash target checks must distinguish an enumeration error from an absent device.
pub(crate) fn enumerate_checked() -> serialport::Result<Vec<PortCandidate>> {
    Ok(serialport::available_ports()?
        .into_iter()
        .map(|port| {
            let (vid, pid) = match port.port_type {
                serialport::SerialPortType::UsbPort(info) => (Some(info.vid), Some(info.pid)),
                _ => (None, None),
            };
            PortCandidate::new(port.port_name, vid, pid)
        })
        .collect())
}

/// A [`SerialLink`] over a blocking `serialport` handle configured for non-blocking reads.
pub struct SerialPortLink {
    port: Box<dyn serialport::SerialPort>,
    /// Bytes [`SerialPortLink::wait`] received, handed out by the next [`SerialLink::read`].
    pending: Vec<u8>,
}

impl SerialPortLink {
    /// Opens `port_name` with a zero read timeout so [`SerialLink::read`] never blocks.
    ///
    /// # Errors
    /// Returns the `serialport` error if the port cannot be opened (in use, access denied, removed).
    pub fn open(port_name: &str) -> serialport::Result<Self> {
        let port = serialport::new(port_name, BAUD)
            .timeout(Duration::from_millis(0))
            .open()?;
        Ok(Self {
            port,
            pending: Vec::new(),
        })
    }

    /// Samples queued input without consuming it. Used only by the opt-in link trace.
    pub(crate) fn queued_input_bytes(&self) -> serialport::Result<usize> {
        self.port
            .bytes_to_read()
            .map(|count| count as usize + self.pending.len())
    }

    /// Blocks until bytes arrive or `timeout` passes, so the device thread reacts to input as it
    /// lands instead of on its next fixed tick (validation row 3.14). Received bytes are kept for
    /// the next `read`; reads themselves stay non-blocking.
    ///
    /// # Errors
    /// Returns the I/O error if the port failed; the caller's next `read` surfaces it as link loss.
    pub fn wait(&mut self, timeout: Duration) -> std::io::Result<()> {
        if !self.pending.is_empty() {
            return Ok(());
        }
        self.port.set_timeout(timeout)?;
        let mut chunk = [0u8; 256];
        let result = self.port.read(&mut chunk);
        self.port.set_timeout(Duration::ZERO)?;
        match result {
            Ok(n) => {
                self.pending.extend_from_slice(&chunk[..n]);
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Ok(()),
            Err(e) => {
                tracing::debug!(error = %e, kind = ?e.kind(), "serial wait failed");
                Err(e)
            }
        }
    }
}

impl SerialLink for SerialPortLink {
    type Error = std::io::Error;

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        if !self.pending.is_empty() {
            let n = buf.len().min(self.pending.len());
            buf[..n].copy_from_slice(&self.pending[..n]);
            self.pending.drain(..n);
            return Ok(n);
        }
        match self.port.read(buf) {
            Ok(n) => Ok(n),
            // A zero-timeout read reports "no data available now" as a timeout; that is 0 bytes, not an error.
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Ok(0),
            Err(e) => {
                tracing::debug!(error = %e, kind = ?e.kind(), "serial read failed");
                Err(e)
            }
        }
    }

    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        self.port.set_timeout(WRITE_TIMEOUT)?;
        let result = Write::write(&mut self.port, buf);
        self.port.set_timeout(Duration::ZERO)?;
        result.inspect_err(|e| {
            tracing::debug!(error = %e, kind = ?e.kind(), len = buf.len(), "serial write failed");
        })
    }

    #[cfg(windows)]
    fn write_disposable(&mut self, buf: &[u8]) -> Option<usize> {
        if !matches!(self.port.bytes_to_write(), Ok(0))
            || self.port.set_timeout(Duration::from_millis(1)).is_err()
        {
            return None;
        }
        let result = Write::write(&mut self.port, buf).unwrap_or(0);
        let _ = self.port.set_timeout(Duration::ZERO);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serialport::{Error, ErrorKind};
    use std::io;

    #[test]
    fn only_a_permission_failure_is_permission_denied() {
        let io = |kind| Error::new(ErrorKind::Io(kind), "open failed");
        assert!(is_permission_denied(&io(io::ErrorKind::PermissionDenied)));
        // Busy, gone and unknown failures are retried quietly, not shown as a permission problem.
        for kind in [
            io::ErrorKind::NotFound,
            io::ErrorKind::TimedOut,
            io::ErrorKind::Other,
            io::ErrorKind::AlreadyExists,
        ] {
            assert!(!is_permission_denied(&io(kind)), "{kind:?}");
        }
        assert!(!is_permission_denied(&Error::new(
            ErrorKind::NoDevice,
            "gone"
        )));
        assert!(!is_permission_denied(&Error::new(
            ErrorKind::InvalidInput,
            "bad"
        )));
    }

    // Raw OS error 13 is EACCES on Unix; on Windows it is ERROR_INVALID_DATA.
    #[cfg(unix)]
    #[test]
    fn a_real_eacces_from_the_os_is_classified() {
        // What the posix backend produces for EACCES on open.
        let from_os: Error = io::Error::from_raw_os_error(13).into();
        assert!(is_permission_denied(&from_os), "{from_os:?}");
    }
}
