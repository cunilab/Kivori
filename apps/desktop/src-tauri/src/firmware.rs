//! Native-only firmware flashing workflow.
//!
//! The webview can only request a flash of the fixed firmware bundled into this binary. Port names
//! and filesystem paths remain inside the native process.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::activity::{ActivityEventKind, SessionActivity};
use crate::catalog::Catalog;
use crate::device::discovery::{default_allowlist, filter_candidates, PortCandidate};
use crate::firmware_bundle::{FirmwareBundle, FirmwareImage};
use crate::identity::{RecoveryRefusal, RestoreOption, WrongProduct};
use crate::uf2;
use serde::Serialize;

mod recovery_target;
mod usb_socket;
use recovery_target::Attachment;
pub(crate) use recovery_target::RecoveryTarget;
use usb_socket::UsbSocket;

/// Maximum time allowed for one flash (entering the bootloader and writing the image).
pub const FLASH_TIMEOUT: Duration = Duration::from_secs(90);
/// Maximum time to wait for the flashed device to reconnect and complete a handshake.
pub const RECONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the bootloader drive may take to appear after the 1200-baud touch.
const BOOTLOADER_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(200);
const RESTORE_CHOICE_TIMEOUT: Duration = Duration::from_secs(180);

include!(concat!(env!("OUT_DIR"), "/firmware_sources.rs"));

/// User-visible firmware flashing phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FirmwarePhase {
    /// No flash has been requested.
    Idle,
    /// Native validation has accepted a queued flash request.
    Preparing,
    /// The native flasher is putting the board in its bootloader and copying the fixed artifact.
    Flashing,
    /// Programming finished; the desktop is waiting for the same device to handshake again.
    Reconnecting,
    /// The same device completed its post-flash handshake.
    Succeeded,
    /// Flashing or required reconnect verification failed.
    Failed,
}

/// Why a firmware update or restore did not complete. A closed set of tokens; the UI owns the wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FlashFailure {
    /// Another program holds the serial port, or the OS denied access to it.
    PortBusy,
    /// The board's bootloader drive (RPI-RP2) did not appear, so it is not in download mode.
    NoDownloadMode,
    /// The bootloader drive appeared but the firmware could not be copied to it.
    WriteFailed,
    /// The flash did not finish in time.
    Timeout,
    /// The user (or an application shutdown) cancelled the flash.
    Cancelled,
    /// The flash stopped waiting while the OS could still be writing the image.
    WriteInterrupted,
    /// The bundled firmware image is missing or could not be prepared.
    ImageUnavailable,
    /// Flashing finished but the device did not come back and verify.
    ReconnectTimedOut,
    /// The bundled image is for another product or board than the connected device; nothing was
    /// written. Both names ride in [`FirmwareStatus::wrong_product`].
    WrongProduct,
    /// More than one product could be on this port; the user picks one in
    /// [`FirmwareStatus::restore_choices`] and restores again. Nothing was written.
    ChooseProduct,
    /// A recovery confirmation expired when the original target or its surroundings changed.
    RecoveryChanged,
    /// No USB socket could be identified for the selected serial device before the restart.
    UsbSocketUnavailable,
    /// The BOOT drive could not be confirmed in the selected USB socket after the restart.
    BootDriveUnconfirmed,
    /// Anything not recognized.
    Unknown,
}

impl FlashFailure {
    /// Every class, in declaration order.
    pub const ALL: [Self; 14] = [
        Self::PortBusy,
        Self::NoDownloadMode,
        Self::WriteFailed,
        Self::Timeout,
        Self::Cancelled,
        Self::WriteInterrupted,
        Self::ImageUnavailable,
        Self::ReconnectTimedOut,
        Self::WrongProduct,
        Self::ChooseProduct,
        Self::RecoveryChanged,
        Self::UsbSocketUnavailable,
        Self::BootDriveUnconfirmed,
        Self::Unknown,
    ];

    /// The token the webview receives (matches the serialized form).
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::PortBusy => "portBusy",
            Self::NoDownloadMode => "noDownloadMode",
            Self::WriteFailed => "writeFailed",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::WriteInterrupted => "writeInterrupted",
            Self::ImageUnavailable => "imageUnavailable",
            Self::ReconnectTimedOut => "reconnectTimedOut",
            Self::WrongProduct => "wrongProduct",
            Self::ChooseProduct => "chooseProduct",
            Self::RecoveryChanged => "recoveryChanged",
            Self::UsbSocketUnavailable => "usbSocketUnavailable",
            Self::BootDriveUnconfirmed => "bootDriveUnconfirmed",
            Self::Unknown => "unknown",
        }
    }

    /// Safe native status text. It carries no port, path or process output.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::PortBusy => "The device port is in use by another program.",
            Self::NoDownloadMode => "The device did not enter firmware download mode.",
            Self::WriteFailed => "The firmware could not be written to the device.",
            Self::Timeout => "Firmware flashing timed out.",
            Self::Cancelled => "Firmware flashing was cancelled.",
            Self::WriteInterrupted => "The firmware write may be incomplete.",
            Self::ImageUnavailable => "Firmware is unavailable in this application build.",
            Self::ReconnectTimedOut => {
                "Firmware flashed, but the device could not be verified after reconnecting."
            }
            Self::WrongProduct => "This firmware is for a different Solmarin product.",
            Self::ChooseProduct => "Choose the Solmarin product and board.",
            Self::RecoveryChanged => "The recovery device changed. Start the restore again.",
            Self::UsbSocketUnavailable => "The USB socket could not be identified. Hold BOOT while plugging in your Solmarin, then choose Restore.",
            Self::BootDriveUnconfirmed => "Your Solmarin may be in BOOT mode. Choose Restore, or hold BOOT while plugging it in again and then choose Restore.",
            Self::Unknown => "Firmware flashing failed.",
        }
    }
}

/// Whether the device's firmware is older than, equal to, or newer than the one bundled here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateAdvice {
    /// The device runs the bundled version.
    UpToDate,
    /// The bundled firmware is newer than the device's.
    UpdateAvailable,
    /// The device runs newer firmware than this app bundles.
    DeviceNewer,
    /// No device connected, no bundled version, or a version that does not parse.
    Unknown,
}

impl UpdateAdvice {
    /// Every advice, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::UpToDate,
        Self::UpdateAvailable,
        Self::DeviceNewer,
        Self::Unknown,
    ];

    /// The token the webview receives (matches the serialized form).
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::UpToDate => "upToDate",
            Self::UpdateAvailable => "updateAvailable",
            Self::DeviceNewer => "deviceNewer",
            Self::Unknown => "unknown",
        }
    }
}

/// Advises whether to update, from the connected device's firmware version and the bundled one.
/// Advice only: nothing ever flashes without an explicit request.
#[must_use]
pub fn update_advice(device: Option<&str>, bundled: Option<&str>) -> UpdateAdvice {
    let (Some(device), Some(bundled)) = (
        device.and_then(parse_triple),
        bundled.and_then(parse_triple),
    ) else {
        return UpdateAdvice::Unknown;
    };
    match device.cmp(&bundled) {
        std::cmp::Ordering::Less => UpdateAdvice::UpdateAvailable,
        std::cmp::Ordering::Equal => UpdateAdvice::UpToDate,
        std::cmp::Ordering::Greater => UpdateAdvice::DeviceNewer,
    }
}

fn parse_triple(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split('.');
    let triple = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(triple)
}

/// What a flash is allowed to touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlashTarget {
    /// A verified, connected device: the post-flash handshake must show the same device identity.
    Verified {
        /// Native-only port name.
        port: String,
        /// Short device-identity hash seen before flashing.
        hash: String,
    },
    /// Recovery of the one allowlisted device present: any compatible device on the port is accepted
    /// afterwards, and its new identity is recorded.
    Recovery {
        /// Native-only port name.
        port: String,
    },
}

impl FlashTarget {
    fn port(&self) -> &str {
        match self {
            Self::Verified { port, .. } | Self::Recovery { port } => port,
        }
    }
}

/// Safe status projection returned to the webview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareStatus {
    /// Whether this app build contains any validated firmware images.
    pub available: bool,
    /// Current native workflow phase.
    pub phase: FirmwarePhase,
    /// Human-readable status with no port, path, or process output.
    pub message: String,
    /// Selected image byte length, or zero when no target is established.
    pub image_size: u64,
    /// Why the last attempt failed, as a token for the UI to word; `None` unless the phase is failed.
    pub failure: Option<FlashFailure>,
    /// Version for the current device or accepted flash target, when known.
    pub bundled_version: Option<String>,
    /// Whether the connected device should be updated, evaluated with the same selected image.
    pub advice: UpdateAdvice,
    /// Both names, set only with [`FlashFailure::WrongProduct`].
    pub wrong_product: Option<WrongProductInfo>,
    /// The product/board pairs to pick from, set only with [`FlashFailure::ChooseProduct`].
    pub restore_choices: Vec<RestoreChoice>,
}

/// The two names shown when an image was refused for a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WrongProductInfo {
    /// What the connected device is.
    pub device: String,
    /// What the bundled image is for.
    pub image: String,
}

/// One product/board pair the user may pick for a restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreChoice {
    /// Only valid for the question that offered this choice.
    pub question_id: u32,
    /// Machine id passed back with the restore request.
    pub id: String,
    /// Name shown to the user.
    pub name: String,
    /// Catalog board machine id.
    pub board: String,
    /// Board name shown to the user.
    pub board_name: String,
    pub model: Option<String>,
    pub recognition_hint: Option<String>,
    pub art: Option<String>,
}

/// Result of a completed programming attempt, consumed by the device runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeTarget {
    /// Resume ordinary candidate discovery after a failed/cancelled flash.
    Discovery,
    /// Reopen only this exact previously-connected port while awaiting handshake verification.
    SamePort(String),
}

/// Small, testable flashing state machine. It retains native-only target data but exposes only a
/// [`FirmwareStatus`] projection to the IPC boundary.
#[derive(Debug, Clone)]
pub struct FlashWorkflow {
    status: FirmwareStatus,
    target: Option<FlashTarget>,
    restore_target: Option<(RecoveryTarget, Instant)>,
    question_id: u32,
    recovered_hash: Option<String>,
    activity: Vec<SessionActivity>,
}

impl FlashWorkflow {
    /// Creates a workflow around the bundled image availability and its byte length.
    #[must_use]
    pub fn new(available: bool, image_size: u64) -> Self {
        let message = if available {
            "Firmware ready to flash.".to_string()
        } else {
            "Firmware is unavailable in this application build.".to_string()
        };
        let mut workflow = Self {
            status: FirmwareStatus {
                available,
                phase: FirmwarePhase::Idle,
                message,
                image_size: if available { image_size } else { 0 },
                failure: None,
                bundled_version: None,
                advice: UpdateAdvice::Unknown,
                wrong_product: None,
                restore_choices: Vec::new(),
            },
            target: None,
            restore_target: None,
            question_id: 0,
            recovered_hash: None,
            activity: Vec::new(),
        };
        workflow.observe(if available {
            ActivityEventKind::FirmwareAvailable
        } else {
            ActivityEventKind::FirmwareUnavailable
        });
        workflow
    }

    /// Refreshes target metadata while idle; an accepted operation keeps its exact image.
    pub fn select_image(&mut self, image: Option<&FirmwareImage<'_>>) {
        if !self.is_busy() {
            self.status.image_size = image.map_or(0, |image| image.bytes().len() as u64);
            self.status.bundled_version = image.map(|image| image.identity().version.clone());
            self.status.advice = UpdateAdvice::Unknown;
        }
    }

    /// Refreshes idle metadata without replacing an IPC reservation or workflow result.
    pub fn refresh_image(
        &mut self,
        image: Option<&FirmwareImage<'_>>,
        device_version: Option<&str>,
        published: &mut FirmwareStatus,
    ) {
        if self.is_busy()
            || matches!(
                published.phase,
                FirmwarePhase::Preparing | FirmwarePhase::Flashing | FirmwarePhase::Reconnecting
            )
        {
            return;
        }
        self.select_image(image);
        self.status.advice = update_advice(device_version, self.status.bundled_version.as_deref());
        published.advice = self.status.advice;
        published.image_size = self.status.image_size;
        published
            .bundled_version
            .clone_from(&self.status.bundled_version);
    }

    /// Returns the safe status projection.
    #[must_use]
    pub fn status(&self) -> &FirmwareStatus {
        &self.status
    }

    /// Whether this workflow owns the serial connection or is waiting to verify its return.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status.phase,
            FirmwarePhase::Preparing | FirmwarePhase::Flashing | FirmwarePhase::Reconnecting
        )
    }

    /// The native-only port reserved for the reconnect check. It is never part of [`FirmwareStatus`].
    #[must_use]
    pub(crate) fn target_port(&self) -> Option<&str> {
        self.target.as_ref().map(FlashTarget::port)
    }

    /// The port to reopen for the post-flash handshake. `None` for a drive-only recovery (empty
    /// port): that board returns on whatever port the OS gives it, so discovery must find it.
    #[must_use]
    pub(crate) fn reconnect_port(&self) -> Option<&str> {
        self.target_port().filter(|port| !port.is_empty())
    }

    /// The short hash of the device accepted by the last recovery. Native-only.
    #[must_use]
    pub fn recovered_hash(&self) -> Option<&str> {
        self.recovered_hash.as_deref()
    }

    /// Drains closed firmware workflow observations for the device task to record and emit.
    pub fn drain_activity(&mut self) -> Vec<SessionActivity> {
        std::mem::take(&mut self.activity)
    }

    /// Validates and reserves the currently connected native target. Returns the port for the device
    /// thread only; callers must never expose it to IPC.
    pub fn request(
        &mut self,
        connected: bool,
        port: Option<&str>,
        device_hash: Option<&str>,
    ) -> Result<String, String> {
        if !self.status.available {
            return Err("Firmware is unavailable in this application build.".to_string());
        }
        if self.is_busy() {
            return Err("A firmware update is already in progress.".to_string());
        }
        if !connected {
            return Err("Connect a compatible device before flashing firmware.".to_string());
        }
        let port =
            port.ok_or_else(|| "The connected device is no longer available.".to_string())?;
        let device_hash = device_hash.ok_or_else(|| {
            "The connected device could not be verified for flashing.".to_string()
        })?;
        self.begin(FlashTarget::Verified {
            port: port.to_string(),
            hash: device_hash.to_string(),
        });
        Ok(port.to_string())
    }

    /// Reserves recovery of a device that cannot be verified (wrong-major firmware, a unit in ROM
    /// download mode). Requires exactly one USB-hinted port, or none while a board held in BOOTSEL
    /// shows its bootloader drive (then the port is empty); the caller must first accept its
    /// product/board recovery policy. Returns the port for the device thread only.
    pub fn request_recovery(&mut self, candidates: &[PortCandidate]) -> Result<String, String> {
        self.request_recovery_with(candidates, uf2::bootloader_drives().len())
    }

    pub(crate) fn request_recovery_target(
        &mut self,
        target: &RecoveryTarget,
    ) -> Result<String, String> {
        match target {
            RecoveryTarget::Drive { .. } => self.request_recovery_with(&[], 1),
            RecoveryTarget::Port { port, .. } => {
                self.request_recovery_with(std::slice::from_ref(port), 0)
            }
        }
    }

    /// [`Self::request_recovery`] with the number of mounted bootloader drives already counted.
    fn request_recovery_with(
        &mut self,
        candidates: &[PortCandidate],
        drives: usize,
    ) -> Result<String, String> {
        if !self.status.available {
            return Err("Firmware is unavailable in this application build.".to_string());
        }
        if self.is_busy() {
            return Err("A firmware update is already in progress.".to_string());
        }
        let found = filter_candidates(candidates, default_allowlist());
        let port = match found.as_slice() {
            [only] if drives == 0 => only.port_name.clone(),
            [] if drives == 1 => String::new(),
            [] if drives > 1 => return Err(
                "More than one board is in firmware download mode; leave only the one to restore."
                    .to_string(),
            ),
            [] => return Err("No Solmarin device was found to restore.".to_string()),
            _ => {
                return Err(
                    "More than one Solmarin device is connected; leave only the one to restore."
                        .to_string(),
                )
            }
        };
        self.begin(FlashTarget::Recovery { port: port.clone() });
        Ok(port)
    }

    fn begin(&mut self, target: FlashTarget) {
        self.target = Some(target);
        self.restore_target = None;
        self.recovered_hash = None;
        self.status.phase = FirmwarePhase::Preparing;
        self.status.message = "Preparing firmware update.".to_string();
        self.status.failure = None;
        self.status.wrong_product = None;
        self.status.restore_choices.clear();
        self.observe(ActivityEventKind::FirmwareFlashRequested);
        self.observe(ActivityEventKind::FirmwarePreparing);
    }

    /// Marks that the native owner released its serial session before starting the flasher.
    pub fn mark_serial_released(&mut self) {
        self.observe(ActivityEventKind::FirmwareSerialReleased);
    }

    /// Marks that the serial session has been released and the flasher now owns the port.
    pub fn mark_flashing(&mut self) {
        self.status.phase = FirmwarePhase::Flashing;
        self.status.message = "Flashing firmware.".to_string();
        self.observe(ActivityEventKind::FirmwareFlasherStarted);
    }

    /// Marks that a queued update lost its device before the flash process could acquire the port.
    pub fn fail_preparation(&mut self) {
        self.fail_preparation_with(FlashFailure::Unknown);
        self.status.message =
            "The connected device is no longer available for firmware flashing.".to_string();
    }

    /// Marks a refused or abandoned preparation with the failure class the UI should explain.
    pub fn fail_preparation_with(&mut self, failure: FlashFailure) {
        self.status.phase = FirmwarePhase::Failed;
        self.status.message = failure.message().to_string();
        self.status.failure = Some(failure);
        self.target = None;
        self.restore_target = None;
        self.status.wrong_product = None;
        self.status.restore_choices.clear();
        self.observe(ActivityEventKind::FirmwarePreparationRejected);
    }

    /// Reports a recovery policy refusal without reserving a target or starting the flasher.
    pub fn refuse_recovery(&mut self, refusal: RecoveryRefusal) {
        match refusal {
            RecoveryRefusal::NoCandidate => self.fail_preparation_with(FlashFailure::Unknown),
        }
    }

    /// Refuses an image for a device it is not for (tier A). Nothing was written; the status
    /// carries both names so the UI can say what the device is and what the image is for.
    pub fn fail_wrong_product(&mut self, refusal: WrongProduct) {
        self.fail_preparation_with(FlashFailure::WrongProduct);
        self.status.wrong_product = Some(WrongProductInfo {
            device: refusal.device,
            image: refusal.image,
        });
    }

    /// Stops recovery until the user confirms the product/board pair for this attachment.
    pub(crate) fn ask_restore_choice(
        &mut self,
        options: Vec<RestoreOption>,
        target: RecoveryTarget,
    ) {
        self.fail_preparation_with(FlashFailure::ChooseProduct);
        self.restore_target = Some((target, Instant::now() + RESTORE_CHOICE_TIMEOUT));
        self.question_id = self.question_id.wrapping_add(1).max(1);
        self.status.restore_choices = options
            .into_iter()
            .map(|option| {
                let product = Catalog::embedded().product(&option.id);
                RestoreChoice {
                    question_id: self.question_id,
                    model: product.map(|entry| entry.model.clone()),
                    recognition_hint: product.and_then(|entry| entry.recognition_hint.clone()),
                    art: product.and_then(|entry| entry.image.as_ref().map(|_| option.id.clone())),
                    id: option.id,
                    name: option.name,
                    board: option.board,
                    board_name: option.board_name,
                }
            })
            .collect();
    }

    pub(crate) fn restore_question(&self) -> Option<u32> {
        self.restore_target.as_ref().map(|_| self.question_id)
    }

    pub(crate) fn dismiss_restore_choice(&mut self, question_id: u32) -> bool {
        if self.restore_question() != Some(question_id) {
            return false;
        }
        self.restore_target = None;
        self.status.restore_choices.clear();
        self.status.phase = FirmwarePhase::Idle;
        self.status.failure = None;
        self.status.message = "Firmware ready to flash.".into();
        true
    }

    pub(crate) fn timeout_restore_choice(&mut self, now: Instant) -> bool {
        if self
            .restore_target
            .as_ref()
            .is_some_and(|(_, deadline)| now >= *deadline)
        {
            self.fail_preparation_with(FlashFailure::RecoveryChanged);
            return true;
        }
        false
    }

    pub(crate) fn expire_restore_choice(&mut self, current: Option<&RecoveryTarget>) -> bool {
        if self
            .restore_target
            .as_ref()
            .is_some_and(|(target, _)| current.is_none_or(|current| !target.matches(current)))
        {
            self.fail_preparation_with(FlashFailure::RecoveryChanged);
            return true;
        }
        false
    }

    pub(crate) fn confirm_restore_choice(
        &mut self,
        question_id: u32,
        product: &str,
        board: &str,
        current: Option<&RecoveryTarget>,
    ) -> Option<RecoveryTarget> {
        self.timeout_restore_choice(Instant::now());
        self.expire_restore_choice(current);
        if self.status.restore_choices.iter().any(|choice| {
            choice.question_id == question_id && choice.id == product && choice.board == board
        }) {
            self.status.restore_choices.clear();
            self.restore_target.take().map(|(target, _)| target)
        } else {
            None
        }
    }

    /// Completes process execution and selects the safe connection-resume mode.
    pub fn finish(&mut self, result: Result<(), FlashFailure>) -> ResumeTarget {
        match result {
            Ok(()) => {
                self.status.phase = FirmwarePhase::Reconnecting;
                self.status.message =
                    "Firmware flashed. Reconnecting to device for verification.".to_string();
                self.observe(ActivityEventKind::FirmwareFlashSucceeded);
                self.observe(ActivityEventKind::FirmwareReconnectWaiting);
                ResumeTarget::SamePort(self.target_port().unwrap_or_default().to_string())
            }
            Err(FlashFailure::WriteInterrupted) => {
                self.status.failure = Some(FlashFailure::WriteInterrupted);
                self.status.message =
                    "The firmware write may be incomplete. Wait for the copy to stop.".into();
                ResumeTarget::Discovery
            }
            Err(failure) => {
                self.record_failed_flash(failure);
                ResumeTarget::Discovery
            }
        }
    }

    fn record_failed_flash(&mut self, failure: FlashFailure) {
        self.status.phase = FirmwarePhase::Failed;
        self.status.message = failure.message().to_string();
        self.status.failure = Some(failure);
        self.target = None;
        self.observe(ActivityEventKind::FirmwareUpdateFailed);
    }

    pub(crate) fn poll_interrupted_write(&mut self, writer: &mut FlashWriter) -> bool {
        if self.status.phase == FirmwarePhase::Flashing
            && self.status.failure == Some(FlashFailure::WriteInterrupted)
            && !writer.is_copying()
        {
            self.record_failed_flash(FlashFailure::WriteInterrupted);
            return true;
        }
        false
    }

    /// Accepts the post-flash handshake only if both its port and already-verified device identity
    /// match the original native target.
    pub fn handshake(&mut self, port: &str, device_hash: &str, compatible: bool) -> bool {
        if self.status.phase != FirmwarePhase::Reconnecting || !compatible {
            return false;
        }
        match &self.target {
            Some(FlashTarget::Verified { port: p, hash }) if p == port && hash == device_hash => {}
            // An empty port is a board that was in its bootloader: any port it comes back on is it.
            Some(FlashTarget::Recovery { port: p }) if p == port || p.is_empty() => {
                self.recovered_hash = Some(device_hash.to_string());
            }
            _ => return false,
        }
        self.status.phase = FirmwarePhase::Succeeded;
        self.status.message = "Firmware update verified.".to_string();
        self.target = None;
        self.observe(ActivityEventKind::FirmwarePostFlashVerified);
        true
    }

    /// Fails a pending post-flash reconnect without treating any later discovered device as success.
    pub fn reconnect_timed_out(&mut self) {
        if self.status.phase == FirmwarePhase::Reconnecting {
            self.status.phase = FirmwarePhase::Failed;
            self.status.message = FlashFailure::ReconnectTimedOut.message().to_string();
            self.status.failure = Some(FlashFailure::ReconnectTimedOut);
            self.target = None;
            self.observe(ActivityEventKind::FirmwareReconnectTimedOut);
        }
    }

    fn observe(&mut self, kind: ActivityEventKind) {
        self.activity.push(SessionActivity::new(kind, None));
    }
}

/// The complete immutable, build-validated image set.
#[must_use]
pub fn bundled_images() -> &'static FirmwareBundle<'static> {
    static IMAGES: std::sync::OnceLock<FirmwareBundle<'static>> = std::sync::OnceLock::new();
    IMAGES.get_or_init(|| {
        FirmwareBundle::parse(FIRMWARE_IMAGES).expect("build-validated firmware images")
    })
}

/// Exact product/board lookup, with no implicit product or first-entry default.
#[must_use]
pub fn image_for(product: u16, board: u16) -> Option<&'static FirmwareImage<'static>> {
    bundled_images().get(product, board)
}

/// Returns the initial status without assuming a device identity.
#[must_use]
pub fn initial_status() -> FirmwareStatus {
    FlashWorkflow::new(!bundled_images().images().is_empty(), 0)
        .status
        .clone()
}

/// Runs an explicitly selected, validated image through the native UF2 flasher: the board is put
/// in its ROM bootloader (or already is, for a recovery), the image is copied to its drive, and the
/// caller then verifies the reconnect handshake. A board already in BOOTSEL uses an empty
/// `port` and the exact drive seen when the recovery request was admitted.
///
/// Cancellation and [`FLASH_TIMEOUT`] are polled. A stalled copy continues to own the writer
/// until it returns, and dropping the writer on shutdown does not block.
///
/// # Errors
/// The [`FlashFailure`] class describing why the image was not flashed.
pub(crate) fn flash_image(
    image: &FirmwareImage<'_>,
    port: &str,
    recovery: Option<RecoveryTarget>,
    cancel: &Arc<AtomicBool>,
    writer: &mut FlashWriter,
) -> Result<(), FlashFailure> {
    let started = Instant::now();
    check_write_budget(cancel, started, FLASH_TIMEOUT)?;
    if writer.is_copying() {
        return Err(FlashFailure::WriteInterrupted);
    }
    let uf2 = uf2::elf_to_uf2(image.bytes()).ok_or(FlashFailure::ImageUnavailable)?;
    let port = port.to_owned();
    let flag = Arc::clone(cancel);
    writer.write_image(uf2, cancel, started, FLASH_TIMEOUT, move || {
        let drive = match &recovery {
            Some(target @ RecoveryTarget::Drive { path, .. }) => {
                target.verify()?;
                path.clone()
            }
            _ if port.is_empty() => return Err(FlashFailure::NoDownloadMode),
            _ => serial_flash_drive(&port, &flag, recovery.as_ref())?,
        };
        Ok(drive.join("solmarin-firmware.uf2"))
    })
}

fn serial_flash_drive(
    port: &str,
    cancel: &AtomicBool,
    recovery: Option<&RecoveryTarget>,
) -> Result<PathBuf, FlashFailure> {
    if let Some(expected) = recovery {
        expected.verify()?;
    }
    let (socket, open_failed) = restart_in_socket(
        || usb_socket::port(port),
        // Windows can report an open error if the board reboots before it returns a handle.
        || match serialport::new(port, 1200).open() {
            Ok(mut serial) => {
                let _ = serial.write_data_terminal_ready(false);
                false
            }
            Err(_) => true,
        },
        cancel,
    )?;
    let (attachment, drive) = await_boot_drive(
        || {
            let status = serial_port_status(port);
            if status != PortStatus::Gone {
                return (status, None);
            }
            let drive = matching_drive(uf2::bootloader_drives(), &socket, usb_socket::drive)
                .and_then(|drive| Some((Attachment::drive(&drive)?, drive)));
            (status, drive)
        },
        open_failed,
        cancel,
        BOOTLOADER_TIMEOUT,
    )?;
    if serial_port_status(port) != PortStatus::Gone || !uf2::is_bootloader_drive(&drive) {
        return Err(FlashFailure::BootDriveUnconfirmed);
    }
    verify_boot_drive(
        &socket,
        &attachment,
        || usb_socket::drive(&drive),
        || Attachment::drive(&drive),
    )?;
    Ok(drive)
}

fn restart_in_socket(
    read_socket: impl FnOnce() -> Option<UsbSocket>,
    restart: impl FnOnce() -> bool,
    cancel: &AtomicBool,
) -> Result<(UsbSocket, bool), FlashFailure> {
    let socket = read_socket().ok_or(FlashFailure::UsbSocketUnavailable)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(FlashFailure::Cancelled);
    }
    Ok((socket, restart()))
}

fn matching_drive(
    drives: Vec<PathBuf>,
    socket: &UsbSocket,
    mut read_socket: impl FnMut(&Path) -> Option<UsbSocket>,
) -> Option<PathBuf> {
    let mut matches = drives
        .into_iter()
        .filter(|drive| read_socket(drive).as_ref() == Some(socket));
    let drive = matches.next()?;
    matches.next().is_none().then_some(drive)
}

fn verify_boot_drive(
    socket: &UsbSocket,
    attachment: &Attachment,
    read_socket: impl FnOnce() -> Option<UsbSocket>,
    read_attachment: impl FnOnce() -> Option<Attachment>,
) -> Result<(), FlashFailure> {
    if read_socket().as_ref() == Some(socket)
        && read_attachment().is_some_and(|current| attachment.matches(&current))
    {
        Ok(())
    } else {
        Err(FlashFailure::BootDriveUnconfirmed)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PortStatus {
    Present,
    Gone,
    Unchecked,
}

fn serial_port_status(port: &str) -> PortStatus {
    let Ok(ports) = crate::device::serial::enumerate_checked() else {
        return PortStatus::Unchecked;
    };
    if port_listed(port, ports.iter().map(|entry| entry.port_name.as_str())) {
        PortStatus::Present
    } else {
        PortStatus::Gone
    }
}

fn port_listed<'a>(port: &str, mut ports: impl Iterator<Item = &'a str>) -> bool {
    ports.any(|name| name == port || (cfg!(windows) && name.eq_ignore_ascii_case(port)))
}

/// Allows one timeout for the serial port to vanish and a second for the BOOT drive to mount.
fn await_boot_drive<T>(
    mut scan: impl FnMut() -> (PortStatus, Option<T>),
    open_failed: bool,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<T, FlashFailure> {
    let mut deadline = Instant::now() + timeout;
    let mut port_disappeared = false;
    let mut last_status = PortStatus::Unchecked;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(FlashFailure::Cancelled);
        }
        if Instant::now() >= deadline {
            break;
        }
        let (status, drive) = scan();
        last_status = status;
        let now = Instant::now();
        if cancel.load(Ordering::SeqCst) {
            return Err(FlashFailure::Cancelled);
        }
        if now >= deadline {
            break;
        }
        if status == PortStatus::Gone {
            if let Some(drive) = drive {
                return Ok(drive);
            }
            if !port_disappeared {
                port_disappeared = true;
                deadline = now + timeout;
            }
        }
        std::thread::sleep(POLL.min(deadline.saturating_duration_since(now)));
    }
    Err(match (port_disappeared, last_status, open_failed) {
        (false, PortStatus::Present, true) => FlashFailure::PortBusy,
        (false, PortStatus::Present, false) => FlashFailure::NoDownloadMode,
        _ => FlashFailure::BootDriveUnconfirmed,
    })
}

fn check_write_budget(
    cancel: &AtomicBool,
    started: Instant,
    timeout: Duration,
) -> Result<(), FlashFailure> {
    if cancel.load(Ordering::SeqCst) {
        return Err(FlashFailure::Cancelled);
    }
    if started.elapsed() >= timeout {
        return Err(FlashFailure::Timeout);
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct FlashWriter {
    interrupted: Option<JoinHandle<Result<(), FlashFailure>>>,
}

impl FlashWriter {
    fn is_copying(&mut self) -> bool {
        if self
            .interrupted
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
        {
            self.interrupted = None;
        }
        self.interrupted.is_some()
    }

    fn run(
        &mut self,
        cancel: &Arc<AtomicBool>,
        started: Instant,
        timeout: Duration,
        write: impl FnOnce() -> Result<(), FlashFailure> + Send + 'static,
    ) -> Result<(), FlashFailure> {
        if self.is_copying() {
            return Err(FlashFailure::WriteInterrupted);
        }
        check_write_budget(cancel, started, timeout)?;
        let flag = Arc::clone(cancel);
        let writer = std::thread::spawn(move || {
            check_write_budget(&flag, started, timeout)?;
            write()
        });
        while !writer.is_finished() {
            if check_write_budget(cancel, started, timeout).is_err() {
                self.interrupted = Some(writer);
                return Err(FlashFailure::WriteInterrupted);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        writer.join().unwrap_or(Err(FlashFailure::WriteFailed))
    }

    fn write_image(
        &mut self,
        uf2: Vec<u8>,
        cancel: &Arc<AtomicBool>,
        started: Instant,
        timeout: Duration,
        checked_path: impl FnOnce() -> Result<PathBuf, FlashFailure> + Send + 'static,
    ) -> Result<(), FlashFailure> {
        let flag = Arc::clone(cancel);
        self.run(cancel, started, timeout, move || {
            let target = checked_path()?;
            check_write_budget(&flag, started, timeout)?;
            let written = (|| {
                let mut file = std::fs::File::create(&target)?;
                file.write_all(&uf2)?;
                // Best effort: the ROM reboots on the last block and can vanish before sync.
                let _ = file.sync_all();
                Ok::<(), std::io::Error>(())
            })();
            // The reconnect handshake is the real success check when the drive vanishes.
            if written.is_ok() || !target.parent().is_some_and(uf2::is_bootloader_drive) {
                Ok(())
            } else {
                Err(FlashFailure::WriteFailed)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive() -> tempfile::TempDir {
        let drive = tempfile::tempdir().unwrap();
        std::fs::write(drive.path().join("INFO_UF2.TXT"), "Board-ID: RPI-RP2\n").unwrap();
        drive
    }

    #[test]
    fn a_drive_only_recovery_has_no_port_to_reopen() {
        let mut flash = FlashWorkflow::new(true, 0);
        flash.begin(FlashTarget::Recovery {
            port: String::new(),
        });
        assert_eq!(flash.reconnect_port(), None);
        flash.begin(FlashTarget::Recovery {
            port: "COM7".into(),
        });
        assert_eq!(flash.reconnect_port(), Some("COM7"));
    }

    #[test]
    fn writes_the_image_and_treats_a_vanished_drive_as_written() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut writer = FlashWriter::default();
        let drive = drive();
        let file = drive.path().join("solmarin-firmware.uf2");
        let target = file.clone();
        assert_eq!(
            writer.write_image(
                vec![7; 512],
                &cancel,
                Instant::now(),
                FLASH_TIMEOUT,
                move || Ok(target)
            ),
            Ok(())
        );
        assert_eq!(std::fs::read(&file).unwrap(), vec![7; 512]);
        // A write error with the drive still mounted is a real failure; with the drive gone it is not.
        let blocked = drive.path().join("not-a-file");
        std::fs::create_dir(&blocked).unwrap();
        assert_eq!(
            writer.write_image(vec![1], &cancel, Instant::now(), FLASH_TIMEOUT, move || Ok(
                blocked
            )),
            Err(FlashFailure::WriteFailed)
        );
        let gone = tempfile::tempdir()
            .unwrap()
            .path()
            .join("RPI-RP2")
            .join("x.uf2");
        assert_eq!(
            writer.write_image(vec![1], &cancel, Instant::now(), FLASH_TIMEOUT, move || Ok(
                gone
            )),
            Ok(())
        );
    }

    #[test]
    fn a_cancel_before_the_copy_never_creates_a_file() {
        let drive = drive();
        let file = drive.path().join("solmarin-firmware.uf2");
        let target = file.clone();
        assert_eq!(
            FlashWriter::default().write_image(
                vec![7; 512],
                &Arc::new(AtomicBool::new(true)),
                Instant::now(),
                FLASH_TIMEOUT,
                move || Ok(target)
            ),
            Err(FlashFailure::Cancelled)
        );
        // Give any wrongly started writer time to open the temporary target.
        std::thread::sleep(Duration::from_millis(100));
        assert!(!file.exists());
    }

    const TIMEOUT: Duration = Duration::from_millis(250);

    fn drives(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    /// A drive lister that answers each poll from `script` and then repeats the last answer.
    // Each step lists the serial ports and the BOOT drives with the sockets they occupy.
    type UsbStep<'a> = (&'a [&'a str], &'a [(&'a str, Option<&'a str>)]);

    fn install_in_socket(steps: &[UsbStep<'_>]) -> Result<PathBuf, FlashFailure> {
        let mut steps = steps.iter();
        await_boot_drive(
            || {
                let (ports, mounted) = steps.next().expect("unexpected extra poll");
                let drive = matching_drive(
                    mounted
                        .iter()
                        .map(|(path, _)| PathBuf::from(path))
                        .collect(),
                    &UsbSocket("target".into()),
                    |drive| {
                        let (_, socket) =
                            mounted.iter().find(|(path, _)| drive == Path::new(path))?;
                        socket.map(|value| UsbSocket(value.into()))
                    },
                );
                let status = if port_listed("selected", ports.iter().copied()) {
                    PortStatus::Present
                } else {
                    PortStatus::Gone
                };
                (status, drive)
            },
            false,
            &AtomicBool::new(false),
            Duration::from_secs(2),
        )
    }

    #[test]
    fn socket_install_keeps_working_with_a_second_serial_board() {
        assert_eq!(
            install_in_socket(&[
                (&["selected", "second"], &[("/old", Some("another"))]),
                (
                    &["second"],
                    &[("/old", Some("another")), ("/right", Some("target"))]
                ),
            ]),
            Ok(PathBuf::from("/right"))
        );
    }

    #[test]
    fn socket_install_skips_the_first_drive_if_it_is_in_another_socket() {
        assert_eq!(
            install_in_socket(&[
                (&[], &[("/other", Some("another"))]),
                (
                    &[],
                    &[("/other", Some("another")), ("/right", Some("target"))]
                ),
            ]),
            Ok(PathBuf::from("/right"))
        );
    }

    #[test]
    fn socket_install_waits_when_the_drive_mounts_before_the_port_leaves() {
        assert_eq!(
            install_in_socket(&[
                (&["selected"], &[("/right", Some("target"))]),
                (&[], &[("/right", Some("target"))]),
            ]),
            Ok(PathBuf::from("/right"))
        );
    }

    #[test]
    fn socket_install_ignores_a_drive_whose_socket_cannot_be_read() {
        assert_eq!(
            install_in_socket(&[
                (&[], &[("/unknown", None)]),
                (&[], &[("/unknown", None), ("/right", Some("target"))]),
            ]),
            Ok(PathBuf::from("/right"))
        );
    }

    #[test]
    fn socket_install_stops_before_restart_if_the_port_socket_cannot_be_read() {
        let cancel = AtomicBool::new(false);
        assert_eq!(
            restart_in_socket(|| None, || panic!("restarted without a socket"), &cancel),
            Err(FlashFailure::UsbSocketUnavailable)
        );
        assert_eq!(
            restart_in_socket(
                || Some(UsbSocket("target".into())),
                || panic!("restarted after cancellation"),
                &AtomicBool::new(true),
            ),
            Err(FlashFailure::Cancelled)
        );
    }

    #[test]
    fn socket_install_reports_busy_when_open_fails_and_port_stays_present() {
        assert_eq!(
            await_boot_drive::<PathBuf>(
                || (PortStatus::Present, None),
                true,
                &AtomicBool::new(false),
                TIMEOUT,
            ),
            Err(FlashFailure::PortBusy)
        );
    }

    #[test]
    fn socket_install_reports_no_download_mode_when_open_succeeds_and_port_stays_present() {
        assert_eq!(
            await_boot_drive::<PathBuf>(
                || (PortStatus::Present, None),
                false,
                &AtomicBool::new(false),
                TIMEOUT,
            ),
            Err(FlashFailure::NoDownloadMode)
        );
    }

    #[test]
    fn socket_install_reports_unconfirmed_when_port_leaves_without_a_drive() {
        let mut statuses =
            std::iter::once(PortStatus::Gone).chain(std::iter::repeat(PortStatus::Present));
        assert_eq!(
            await_boot_drive::<PathBuf>(
                || (statuses.next().unwrap(), None),
                true,
                &AtomicBool::new(false),
                TIMEOUT,
            ),
            Err(FlashFailure::BootDriveUnconfirmed)
        );
    }

    #[test]
    fn socket_install_reports_unconfirmed_when_open_and_port_enumeration_fail() {
        assert_eq!(
            await_boot_drive::<PathBuf>(
                || (PortStatus::Unchecked, None),
                true,
                &AtomicBool::new(false),
                TIMEOUT,
            ),
            Err(FlashFailure::BootDriveUnconfirmed)
        );
    }

    #[test]
    fn socket_install_accepts_the_confirmed_drive_after_an_open_error() {
        let drive = PathBuf::from("/right");
        assert_eq!(
            await_boot_drive(
                || (PortStatus::Gone, Some(drive.clone())),
                true,
                &AtomicBool::new(false),
                TIMEOUT,
            ),
            Ok(drive)
        );
    }

    #[test]
    fn socket_install_checks_the_attachment_and_socket_again_before_writing() {
        let socket = UsbSocket("target".into());
        let attachment = Attachment::test_attachment("volume");
        for (location, key, expected) in [
            (Some("target"), "volume", Ok(())),
            (
                Some("other"),
                "volume",
                Err(FlashFailure::BootDriveUnconfirmed),
            ),
            (None, "volume", Err(FlashFailure::BootDriveUnconfirmed)),
            (
                Some("target"),
                "new volume",
                Err(FlashFailure::BootDriveUnconfirmed),
            ),
        ] {
            assert_eq!(
                verify_boot_drive(
                    &socket,
                    &attachment,
                    || location.map(|value| UsbSocket(value.into())),
                    || Some(Attachment::test_attachment(key)),
                ),
                expected
            );
        }
    }

    #[test]
    fn cancelling_while_waiting_for_the_drive_returns_within_a_poll() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        assert_eq!(
            await_boot_drive(
                || {
                    cancel.store(true, Ordering::SeqCst);
                    (PortStatus::Gone, Some(PathBuf::from("/right")))
                },
                false,
                &cancel,
                Duration::from_secs(30),
            ),
            Err(FlashFailure::Cancelled)
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            await_boot_drive::<PathBuf>(
                || panic!("scanned after cancellation"),
                false,
                &cancel,
                Duration::from_secs(30),
            ),
            Err(FlashFailure::Cancelled)
        );
    }

    #[test]
    fn a_stalled_copy_keeps_owning_the_writer_after_a_timeout_or_cancel() {
        for cancelled in [false, true] {
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&cancel);
            let mut writer = FlashWriter::default();
            let (release, wait) = std::sync::mpsc::channel();
            let started = Instant::now();
            let result = writer.run(&cancel, started, TIMEOUT, move || {
                flag.store(cancelled, Ordering::SeqCst);
                wait.recv().unwrap();
                Ok(())
            });
            assert_eq!(result, Err(FlashFailure::WriteInterrupted));
            assert!(started.elapsed() < Duration::from_secs(2));

            let mut flash = FlashWorkflow::new(true, 0);
            flash.mark_flashing();
            flash.finish(result);
            assert!(flash.is_busy());
            assert!(flash.status().message.contains("may be incomplete"));
            assert!(!flash.poll_interrupted_write(&mut writer));
            assert_eq!(
                writer.run(&cancel, Instant::now(), TIMEOUT, || panic!("second writer")),
                Err(FlashFailure::WriteInterrupted)
            );

            release.send(()).unwrap();
            while !flash.poll_interrupted_write(&mut writer) {
                assert!(started.elapsed() < Duration::from_secs(2));
                std::thread::yield_now();
            }
            assert!(!flash.is_busy());
            assert_eq!(flash.status().failure, Some(FlashFailure::WriteInterrupted));
            cancel.store(false, Ordering::SeqCst);
            assert_eq!(
                writer.run(&cancel, Instant::now(), TIMEOUT, || Ok(())),
                Ok(())
            );
        }
    }

    #[test]
    fn a_copy_past_the_flash_deadline_never_starts() {
        let mut writer = FlashWriter::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let late = Instant::now() - Duration::from_secs(10);
        assert_eq!(
            writer.run(&cancel, late, TIMEOUT, || panic!("late writer")),
            Err(FlashFailure::Timeout)
        );
    }

    #[test]
    fn a_failed_write_is_write_failed_only_while_the_drive_is_still_mounted() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut writer = FlashWriter::default();
        let mounted = drive();
        // The directory the image should land in is read-only in effect: the target is a directory.
        let blocked = mounted.path().join("solmarin-firmware.uf2");
        std::fs::create_dir(&blocked).unwrap();
        let target = blocked.clone();
        assert_eq!(
            writer.write_image(
                vec![1; 512],
                &cancel,
                Instant::now(),
                FLASH_TIMEOUT,
                move || Ok(target)
            ),
            Err(FlashFailure::WriteFailed)
        );
        // Same error, but the drive (its INFO_UF2.TXT) is gone: the board rebooted, so it counts as written.
        std::fs::remove_file(mounted.path().join("INFO_UF2.TXT")).unwrap();
        assert_eq!(
            writer.write_image(
                vec![1; 512],
                &cancel,
                Instant::now(),
                FLASH_TIMEOUT,
                move || Ok(blocked)
            ),
            Ok(())
        );
    }

    #[test]
    fn a_drive_only_recovery_needs_exactly_one_drive_and_a_port_needs_exactly_one_solmarin() {
        let port = |name: &str, vid, pid| PortCandidate::new(name, Some(vid), Some(pid));
        let (c3, rp) = (port("COM7", 0x303A, 0x1001), port("COM8", 0x2E8A, 0x000A));
        let fresh = || FlashWorkflow::new(true, 512);
        // No port: the single mounted drive is used (empty port), none or several are refused.
        let mut flash = fresh();
        assert_eq!(flash.request_recovery_with(&[], 1), Ok(String::new()));
        assert_eq!(flash.reconnect_port(), None);
        assert_eq!(flash.status().phase, FirmwarePhase::Preparing);
        for drives in [0, 2, 5] {
            let mut flash = fresh();
            assert!(flash.request_recovery_with(&[], drives).is_err());
            assert_eq!(flash.status().phase, FirmwarePhase::Idle);
        }
        // A serial candidate and a mounted recovery drive are two targets.
        assert_eq!(
            fresh().request_recovery_with(std::slice::from_ref(&rp), 0),
            Ok("COM8".to_string())
        );
        for drives in [1, 2] {
            assert!(fresh()
                .request_recovery_with(std::slice::from_ref(&rp), drives)
                .is_err());
        }
        for drives in [0, 1, 2] {
            assert!(fresh()
                .request_recovery_with(&[c3.clone(), rp.clone()], drives)
                .is_err());
        }
        // A foreign serial port is not a candidate, so a lone drive is still a drive-only recovery.
        let foreign = port("COM1", 0x0403, 0x6001);
        assert_eq!(
            fresh().request_recovery_with(&[foreign], 1),
            Ok(String::new())
        );
        // Busy and unavailable are refused first.
        let mut busy = fresh();
        busy.request_recovery_with(&[], 1).unwrap();
        assert!(busy.request_recovery_with(&[], 1).is_err());
        assert!(FlashWorkflow::new(false, 0)
            .request_recovery_with(&[], 1)
            .is_err());
    }

    fn mounted(path: &str, key: &str) -> RecoveryTarget {
        RecoveryTarget::Drive {
            path: PathBuf::from(path),
            attachment: Attachment::test_attachment(key),
        }
    }

    fn options() -> Vec<RestoreOption> {
        ["first", "second"]
            .map(|id| RestoreOption {
                id: id.into(),
                name: id.into(),
                board: "board-a".into(),
                board_name: "Board A".into(),
            })
            .into()
    }

    #[test]
    fn a_recovery_question_expires_when_the_attachment_or_targets_change() {
        let original = mounted("E:\\", "mount-1");
        let changed_letter = mounted("F:\\", "mount-1");
        let same_letter = mounted("E:\\", "mount-2");
        let port = PortCandidate::new("COM8", Some(0x2E8A), Some(0x000A));
        let conflicting_port = RecoveryTarget::detect(&[port], &drives(&["E:\\"]));
        let conflicting_drive = RecoveryTarget::detect(&[], &drives(&["E:\\", "F:\\"]));
        assert!(conflicting_port.is_err() && conflicting_drive.is_err());
        for current in [
            None,
            Some(&changed_letter),
            Some(&same_letter),
            conflicting_port.as_ref().ok(),
            conflicting_drive.as_ref().ok(),
        ] {
            let mut flash = FlashWorkflow::new(true, 512);
            flash.ask_restore_choice(options(), original.clone());
            assert!(flash.expire_restore_choice(current));
            assert!(flash.status().restore_choices.is_empty());
            assert_eq!(flash.status().failure, Some(FlashFailure::RecoveryChanged));
            assert!(flash
                .confirm_restore_choice(1, "first", "board-a", Some(&original))
                .is_none());
        }
    }

    #[test]
    fn an_answer_can_only_use_its_live_question_once() {
        let target = mounted("E:\\", "mount-1");
        let mut flash = FlashWorkflow::new(true, 512);
        assert!(flash
            .confirm_restore_choice(1, "first", "board-a", Some(&target))
            .is_none());
        flash.ask_restore_choice(options(), target.clone());
        assert_eq!(flash.status().restore_choices.len(), 2);
        flash.refuse_recovery(RecoveryRefusal::NoCandidate);
        assert_eq!(flash.status().failure, Some(FlashFailure::Unknown));
        assert!(!flash.is_busy());
        assert!(flash.status().restore_choices.is_empty());

        flash.ask_restore_choice(options(), target.clone());
        let id = flash.status().restore_choices[0].question_id;
        assert!(flash
            .confirm_restore_choice(id - 1, "first", "board-a", Some(&target))
            .is_none());
        assert!(flash
            .confirm_restore_choice(id, "first", "board-b", Some(&target))
            .is_none());
        assert!(flash
            .confirm_restore_choice(id, "first", "board-a", Some(&target))
            .is_some());
        assert!(flash
            .confirm_restore_choice(id, "first", "board-a", Some(&target))
            .is_none());
    }

    #[test]
    fn a_dismissed_or_timed_out_question_cannot_authorize_recovery() {
        let target = mounted("E:\\", "mount-1");
        let mut flash = FlashWorkflow::new(true, 512);
        flash.ask_restore_choice(options(), target.clone());
        let first = flash.restore_question().unwrap();
        assert!(flash.dismiss_restore_choice(first));
        assert_eq!(flash.status().phase, FirmwarePhase::Idle);
        assert!(flash.status().restore_choices.is_empty());
        assert!(flash
            .confirm_restore_choice(first, "first", "board-a", Some(&target))
            .is_none());

        flash.ask_restore_choice(options(), target.clone());
        let next = flash.restore_question().unwrap();
        assert!(!flash.dismiss_restore_choice(first));
        assert!(!flash.timeout_restore_choice(Instant::now()));
        assert!(flash.timeout_restore_choice(Instant::now() + RESTORE_CHOICE_TIMEOUT));
        assert_eq!(flash.status().failure, Some(FlashFailure::RecoveryChanged));
        assert!(flash.status().restore_choices.is_empty());
        assert!(flash
            .confirm_restore_choice(next, "first", "board-a", Some(&target))
            .is_none());
    }

    #[test]
    fn a_target_that_fails_the_final_check_is_never_opened() {
        let drive = drive();
        let path = drive.path().join("solmarin-firmware.uf2");
        let result = FlashWriter::default().write_image(
            vec![1; 512],
            &Arc::new(AtomicBool::new(false)),
            Instant::now(),
            FLASH_TIMEOUT,
            || Err(FlashFailure::RecoveryChanged),
        );
        assert_eq!(result, Err(FlashFailure::RecoveryChanged));
        assert!(!path.exists());
    }

    fn kinds(flash: &mut FlashWorkflow) -> Vec<ActivityEventKind> {
        flash.drain_activity().into_iter().map(|a| a.kind).collect()
    }

    #[test]
    fn a_drive_only_recovery_walks_the_phases_in_order_and_accepts_the_board_on_any_port() {
        use ActivityEventKind as K;
        let mut flash = FlashWorkflow::new(true, 512);
        flash.drain_activity();
        assert_eq!(flash.request_recovery_with(&[], 1), Ok(String::new()));
        assert_eq!(flash.status().phase, FirmwarePhase::Preparing);
        flash.mark_serial_released();
        flash.mark_flashing();
        assert_eq!(flash.status().phase, FirmwarePhase::Flashing);
        assert_eq!(flash.finish(Ok(())), ResumeTarget::SamePort(String::new()));
        assert_eq!(flash.status().phase, FirmwarePhase::Reconnecting);
        assert_eq!(
            flash.reconnect_port(),
            None,
            "discovery must find the board"
        );
        assert!(flash.is_busy());
        // An incompatible device is no recovery; a compatible one on whichever port is.
        assert!(!flash.handshake("/dev/cu.usbmodem1", "0badf00d", false));
        assert_eq!(flash.status().phase, FirmwarePhase::Reconnecting);
        assert!(flash.handshake("/dev/cu.usbmodem9", "0badf00d", true));
        assert_eq!(flash.status().phase, FirmwarePhase::Succeeded);
        assert_eq!(flash.recovered_hash(), Some("0badf00d"));
        assert!(!flash.is_busy());
        assert_eq!(
            kinds(&mut flash),
            [
                K::FirmwareFlashRequested,
                K::FirmwarePreparing,
                K::FirmwareSerialReleased,
                K::FirmwareFlasherStarted,
                K::FirmwareFlashSucceeded,
                K::FirmwareReconnectWaiting,
                K::FirmwarePostFlashVerified,
            ]
        );
        // The success is spent: a late second handshake, or a timeout, changes nothing.
        assert!(!flash.handshake("/dev/cu.usbmodem9", "0badf00d", true));
        flash.reconnect_timed_out();
        assert_eq!(flash.status().phase, FirmwarePhase::Succeeded);
    }

    #[test]
    fn a_cancelled_or_unreconnected_drive_only_recovery_fails_and_never_accepts_a_later_device() {
        for end in ["cancelled", "write failed", "no reconnect"] {
            let mut flash = FlashWorkflow::new(true, 512);
            flash.request_recovery_with(&[], 1).unwrap();
            flash.mark_serial_released();
            flash.mark_flashing();
            let expected = match end {
                "cancelled" => {
                    assert_eq!(
                        flash.finish(Err(FlashFailure::Cancelled)),
                        ResumeTarget::Discovery
                    );
                    FlashFailure::Cancelled
                }
                "write failed" => {
                    assert_eq!(
                        flash.finish(Err(FlashFailure::WriteFailed)),
                        ResumeTarget::Discovery
                    );
                    FlashFailure::WriteFailed
                }
                _ => {
                    flash.finish(Ok(()));
                    flash.reconnect_timed_out();
                    FlashFailure::ReconnectTimedOut
                }
            };
            assert_eq!(flash.status().phase, FirmwarePhase::Failed, "{end}");
            assert_eq!(flash.status().failure, Some(expected), "{end}");
            assert!(!flash.is_busy());
            assert!(
                !flash.handshake("/dev/cu.usbmodem9", "0badf00d", true),
                "{end}"
            );
            assert_eq!(flash.recovered_hash(), None);
            assert_eq!(flash.status().phase, FirmwarePhase::Failed);
            // The next attempt starts clean.
            assert_eq!(flash.request_recovery_with(&[], 1), Ok(String::new()));
            assert_eq!(flash.status().failure, None);
        }
    }

    #[test]
    fn a_verified_update_waits_on_its_own_port_and_a_board_swapped_on_the_way_back_fails() {
        let mut flash = FlashWorkflow::new(true, 512);
        flash
            .request(true, Some("COM7"), Some("capstan-rp2040"))
            .unwrap();
        assert_eq!(
            flash.finish(Ok(())),
            ResumeTarget::SamePort("COM7".to_string())
        );
        assert_eq!(flash.reconnect_port(), Some("COM7"));
        // Same unit on another port, or another unit on this one: neither is the flashed board.
        assert!(!flash.handshake("COM8", "capstan-rp2040", true));
        assert!(!flash.handshake("COM7", "other-unit", true));
        assert_eq!(flash.status().phase, FirmwarePhase::Reconnecting);
        flash.reconnect_timed_out();
        assert_eq!(
            flash.status().failure,
            Some(FlashFailure::ReconnectTimedOut)
        );
        assert!(!flash.handshake("COM7", "capstan-rp2040", true));
    }
}
