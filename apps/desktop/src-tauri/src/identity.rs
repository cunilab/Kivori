//! What the desktop knows about which product a connected device is (ADR-0014): the identity the
//! device reported (or the legacy default for one that reports nothing), its resolution to a
//! catalog entry, and the decisions that depend on it (the flashing guard and the recovery pick).
//!
//! Numbers resolve only through [`Catalog::by_wire`]; an unknown number is shown as such and never
//! guessed into a known product.

use solmarin_model::{Capabilities, ConnectionState};
use solmarin_protocol::{Identity, IdentitySource as WireSource};

use crate::catalog::{Board, Catalog, Product, UsbId};
use crate::firmware_marker::ImageIdentity;

/// The product a device that sends no `Identity` is (every unit shipped before `PRODUCT_IDENTITY_V1`).
const LEGACY_PRODUCT: &str = "capstan";
/// The board a device that sends no `Identity` is.
const LEGACY_BOARD: &str = "c3-supermini";

/// Where a device's identity came from. `Legacy` exists only on the desktop: it is the answer for
/// a device that did not negotiate `PRODUCT_IDENTITY_V1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentitySource {
    /// The device sent no identity; assumed the fixed legacy product/board (ADR-0014).
    Legacy,
    /// Compiled into the device's firmware.
    Build,
    /// Read from the one-time identity record burned into the chip.
    Chip,
}

impl IdentitySource {
    /// The token the webview receives.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Build => "build",
            Self::Chip => "chip",
        }
    }

    /// Every source, in declaration order.
    pub const ALL: [Self; 3] = [Self::Legacy, Self::Build, Self::Chip];
}

/// The identity of a connected device. Connection scoped: it lives and dies with the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// Product wire number.
    pub product: u16,
    /// Board wire number.
    pub board: u16,
    /// Hardware revision, `None` until provisioning burned one.
    pub hw_rev: Option<u8>,
    /// Where the numbers came from.
    pub source: IdentitySource,
}

impl DeviceIdentity {
    /// The fixed legacy identity of a device that reported none, revision unknown (ADR-0014).
    ///
    /// # Panics
    /// If the embedded catalog lacks the legacy product or board (the catalog tests rule that out).
    #[must_use]
    pub fn legacy() -> Self {
        let catalog = Catalog::embedded();
        let product = catalog
            .product(LEGACY_PRODUCT)
            .expect("catalog has the legacy product");
        let board = product
            .boards
            .iter()
            .find(|b| b.id == LEGACY_BOARD)
            .expect("catalog has the legacy board");
        Self {
            product: product.number,
            board: board.number,
            hw_rev: None,
            source: IdentitySource::Legacy,
        }
    }

    /// The identity carried by an `Identity` message.
    #[must_use]
    pub fn from_wire(message: &Identity) -> Self {
        Self {
            product: message.product,
            board: message.board,
            hw_rev: message.hw_rev,
            source: match message.source {
                WireSource::Build => IdentitySource::Build,
                WireSource::Chip => IdentitySource::Chip,
            },
        }
    }

    /// The catalog entries for this identity, if both numbers are known.
    #[must_use]
    pub fn resolve(&self) -> Option<(&'static Product, &'static Board)> {
        Catalog::embedded().by_wire(self.product, self.board)
    }

    /// Product name for the UI; an unknown number is shown as such.
    #[must_use]
    pub fn product_name(&self) -> String {
        names(Catalog::embedded(), self.product, self.board).0
    }

    /// Board name for the UI; an unknown number is shown as such.
    #[must_use]
    pub fn board_name(&self) -> String {
        names(Catalog::embedded(), self.product, self.board).1
    }

    /// "Product on Board", as shown beside a flashing refusal.
    #[must_use]
    pub fn label(&self) -> String {
        label(Catalog::embedded(), self.product, self.board)
    }
}

/// The product and board names for a pair of wire numbers, each shown as unknown when the catalog
/// lacks it.
fn names(catalog: &Catalog, product: u16, board: u16) -> (String, String) {
    let product_name = catalog
        .products()
        .iter()
        .find(|p| p.number == product)
        .map_or_else(
            || format!("Unknown product ({product})"),
            |p| p.display_name.clone(),
        );
    let board_name = catalog.by_wire(product, board).map_or_else(
        || format!("Unknown board ({board})"),
        |(_, b)| b.display_name.clone(),
    );
    (product_name, board_name)
}

fn label(catalog: &Catalog, product: u16, board: u16) -> String {
    let (product, board) = names(catalog, product, board);
    format!("{product} on {board}")
}

/// Every capability name the catalog may require, with its flag.
pub const CAPABILITY_NAMES: [(&str, Capabilities); 13] = [
    ("PRODUCT_IDENTITY_V1", Capabilities::PRODUCT_IDENTITY_V1),
    ("BOBBER_LINK_V1", Capabilities::BOBBER_LINK_V1),
    ("MASCOT_INTERACTION", Capabilities::MASCOT_INTERACTION),
    ("PHYSICAL_INPUT_V1", Capabilities::PHYSICAL_INPUT_V1),
    ("PRESENTATION_V1", Capabilities::PRESENTATION_V1),
    ("BUTTON_INPUT_V1", Capabilities::BUTTON_INPUT_V1),
    ("DESK_STATUS_V1", Capabilities::DESK_STATUS_V1),
    ("ACTION_FEEDBACK_V1", Capabilities::ACTION_FEEDBACK_V1),
    ("DOUBLE_PRESS_V1", Capabilities::DOUBLE_PRESS_V1),
    ("MEDIA_INFO_V1", Capabilities::MEDIA_INFO_V1),
    ("CONTROL_LABELS_V1", Capabilities::CONTROL_LABELS_V1),
    ("CONTEXT_BUTTONS_V1", Capabilities::CONTEXT_BUTTONS_V1),
    ("HOST_TAKEOVERS_V1", Capabilities::HOST_TAKEOVERS_V1),
];

/// Whether a device lacks a capability the catalog requires of its product. Such a device cannot
/// work fully with this app, so its firmware update is a required one. A product the catalog does
/// not know requires nothing here (it is never offered firmware anyway).
#[must_use]
pub fn missing_required_capabilities(identity: &DeviceIdentity, negotiated: Capabilities) -> bool {
    let Some((product, _)) = identity.resolve() else {
        return false;
    };
    product.required_capabilities.iter().any(|name| {
        CAPABILITY_NAMES
            .iter()
            .find(|(known, _)| known == name)
            .is_some_and(|(_, flag)| !negotiated.contains(*flag))
    })
}

/// Why an image was refused for a device: both names, for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrongProduct {
    /// What the device is.
    pub device: String,
    /// What the image is for.
    pub image: String,
}

/// Tier A of ADR-0016: the image's identity record must name the connected device's product and
/// board. A device without identity uses the fixed legacy pair (ADR-0014).
///
/// # Errors
/// [`WrongProduct`] naming both sides when they differ (including a device whose numbers the
/// catalog does not know).
pub fn check_image_for_device(
    image: &ImageIdentity,
    device: &DeviceIdentity,
) -> Result<(), WrongProduct> {
    if image.product == device.product && image.board == device.board {
        return Ok(());
    }
    Err(WrongProduct {
        device: device.label(),
        image: label(Catalog::embedded(), image.product, image.board),
    })
}

/// One exact catalog product/board pair offered for explicit recovery confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOption {
    /// Machine id of the product.
    pub id: String,
    /// Name shown to the user.
    pub name: String,
    /// Catalog board machine id.
    pub board: String,
    /// Catalog board name shown beside the product.
    pub board_name: String,
}

/// What recovery (no handshake possible) does about which product's firmware to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryDecision {
    /// A hardware target established independently of bundled image availability.
    Proceed {
        /// Product wire number.
        product: u16,
        /// Board wire number.
        board: u16,
    },
    /// The user must pick a catalog pair and confirm it before recovery can continue.
    Choose(Vec<RestoreOption>),
    /// Recovery cannot establish a supported, matching product/board target.
    Refuse(RecoveryRefusal),
}

/// Why recovery must stop before reserving a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryRefusal {
    /// No catalog candidate for the port, or the chosen product is not one of its candidates.
    NoCandidate,
}

/// Binds recovery evidence to exactly one allowlisted port from this enumeration snapshot.
/// A connected session must belong to the selected port and have a verified identity.
#[must_use]
pub fn decide_recovery_for_port(
    catalog: &Catalog,
    ports: &[&crate::device::discovery::PortCandidate],
    chosen: Option<&str>,
    chosen_board: Option<&str>,
    connected_port: Option<&str>,
    reported: Option<&DeviceIdentity>,
    state: ConnectionState,
) -> RecoveryDecision {
    let [port] = ports else {
        return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
    };
    let Some(usb) = port.vid.zip(port.pid) else {
        return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
    };
    let same_port = connected_port == Some(port.port_name.as_str());
    if state == ConnectionState::Connected && (!same_port || reported.is_none()) {
        return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
    }
    decide_recovery(
        catalog,
        Some(usb),
        chosen,
        chosen_board,
        reported.filter(|_| same_port),
    )
}

/// Resolves a recovery target before image lookup. USB hints and explicit product/board choices must
/// leave exactly one catalog pair. A live identity for this port overrides USB hints; an unknown
/// identity is refused. Image availability and ordering never identify hardware.
#[must_use]
pub fn decide_recovery(
    catalog: &Catalog,
    usb: Option<UsbId>,
    chosen: Option<&str>,
    chosen_board: Option<&str>,
    reported: Option<&DeviceIdentity>,
) -> RecoveryDecision {
    if chosen_board.is_some() && chosen.is_none() {
        return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
    }
    if let Some(device) = reported {
        let Some((product, board)) = catalog.by_wire(device.product, device.board) else {
            return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
        };
        if chosen.is_some_and(|id| id != product.id)
            || chosen_board.is_some_and(|id| id != board.id)
        {
            return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
        }
        return RecoveryDecision::Proceed {
            product: device.product,
            board: device.board,
        };
    }
    let mut candidates: Vec<(&Product, &Board)> = catalog
        .products()
        .iter()
        .flat_map(|p| p.boards.iter().map(move |b| (p, b)))
        .filter(|(_, b)| b.firmware.is_some() && usb.is_none_or(|id| b.usb.contains(&id)))
        .collect();
    if let Some(id) = chosen {
        candidates.retain(|(product, _)| product.id == id);
    }
    if let Some(id) = chosen_board {
        candidates.retain(|(_, board)| board.id == id);
    }
    if candidates.is_empty() {
        return RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate);
    }
    let confirm_bare_drive = usb.is_none() && chosen_board.is_none();
    if candidates.len() != 1 || confirm_bare_drive {
        return RecoveryDecision::Choose(candidates.into_iter().map(restore_option).collect());
    }
    let (product, board) = candidates[0];
    RecoveryDecision::Proceed {
        product: product.number,
        board: board.number,
    }
}

fn restore_option((product, board): (&Product, &Board)) -> RestoreOption {
    RestoreOption {
        id: product.id.clone(),
        name: product.display_name.clone(),
        board: board.id.clone(),
        board_name: board.display_name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(product: u16, board: u16) -> ImageIdentity {
        ImageIdentity {
            product,
            board,
            version: "0.1.0".into(),
            min_protocol: (0, 1),
        }
    }

    fn device(product: u16, board: u16) -> DeviceIdentity {
        DeviceIdentity {
            product,
            board,
            hw_rev: None,
            source: IdentitySource::Build,
        }
    }

    /// A two-product catalog: `capstan` and a pretend second product sharing the C3 SuperMini USB ids.
    fn two_products() -> Catalog {
        let registry =
            "[products]\ncapstan = 1\nlamp = 2\n[boards]\nc3-supermini = 1\nrp2350 = 2\n";
        let product = |name: &str, board: &str, usb: &str| {
            format!(
                "display_name = \"{name}\"\nshort_name = \"{name}\"\nmodel = \"SLM-X1\"\n\
                 required_capabilities = []\n[boards.{board}]\n\
                 display_name = \"B\"\nflash = \"uf2\"\nusb = [\"{usb}\"]\n\
                 [boards.{board}.firmware]\ncrate = \"fw\"\nartifact = \"a\"\nmin_protocol = \"0.1\"\n"
            )
        };
        Catalog::parse(
            registry,
            &[
                (
                    "capstan",
                    &product("Solmarin Capstan", "c3-supermini", "303A:1001"),
                ),
                ("lamp", &product("Lamp", "c3-supermini", "303A:1001")),
            ],
        )
        .expect("valid catalog")
    }

    #[test]
    fn legacy_is_capstan_on_the_c3_supermini_with_unknown_revision() {
        let legacy = DeviceIdentity::legacy();
        assert_eq!((legacy.product, legacy.board), (1, 1));
        assert_eq!(legacy.hw_rev, None);
        assert_eq!(legacy.source, IdentitySource::Legacy);
        let (product, board) = legacy.resolve().expect("known");
        assert_eq!(
            (product.id.as_str(), board.id.as_str()),
            ("capstan", "c3-supermini")
        );
        assert_eq!(legacy.label(), "Solmarin Capstan on C3 SuperMini");
    }

    #[test]
    fn wire_identities_keep_their_source_and_revision() {
        let wire = Identity {
            session: 9,
            product: 1,
            board: 1,
            hw_rev: Some(3),
            source: WireSource::Chip,
        };
        let id = DeviceIdentity::from_wire(&wire);
        assert_eq!((id.hw_rev, id.source), (Some(3), IdentitySource::Chip));
        assert!(id.resolve().is_some());
    }

    #[test]
    fn unknown_numbers_are_named_as_unknown_and_never_resolved() {
        let unknown = device(9, 1);
        assert!(unknown.resolve().is_none());
        assert_eq!(unknown.product_name(), "Unknown product (9)");
        let board = device(1, 7);
        assert!(board.resolve().is_none());
        assert_eq!(board.product_name(), "Solmarin Capstan");
        assert_eq!(board.board_name(), "Unknown board (7)");
    }

    #[test]
    fn the_guard_passes_a_matching_device_and_the_legacy_one() {
        assert_eq!(check_image_for_device(&image(1, 1), &device(1, 1)), Ok(()));
        assert_eq!(
            check_image_for_device(&image(1, 1), &DeviceIdentity::legacy()),
            Ok(())
        );
    }

    #[test]
    fn the_guard_refuses_another_product_board_or_unknown_device_naming_both() {
        for (other, device_label) in [
            (device(9, 1), "Unknown product (9) on Unknown board (1)"),
            (device(1, 3), "Solmarin Capstan on Unknown board (3)"),
        ] {
            assert_eq!(
                check_image_for_device(&image(1, 1), &other),
                Err(WrongProduct {
                    device: device_label.into(),
                    image: "Solmarin Capstan on C3 SuperMini".into(),
                })
            );
        }
    }

    #[test]
    fn bare_boot_drive_needs_an_exact_pair_even_when_a_product_has_one_board() {
        let catalog = Catalog::embedded();
        assert!(matches!(
            decide_recovery(catalog, None, Some("bobber"), None, None),
            RecoveryDecision::Choose(options) if options.len() == 1 && options[0].id == "bobber"
        ));
        let (product, board) = catalog.by_wire(2, 2).unwrap();
        assert_eq!(
            decide_recovery(catalog, None, Some(&product.id), Some(&board.id), None),
            RecoveryDecision::Proceed {
                product: 2,
                board: 2
            }
        );
    }

    #[test]
    fn recovery_requires_an_explicit_product_for_the_shared_rp2040_ids() {
        let expected = RecoveryDecision::Proceed {
            product: 1,
            board: 2,
        };
        for usb in [Some((0x2E8A, 0x000A)), None] {
            let RecoveryDecision::Choose(choices) =
                decide_recovery(Catalog::embedded(), usb, None, None, None)
            else {
                panic!("the USB ids cannot identify a product")
            };
            assert!(choices
                .iter()
                .any(|choice| choice.id == "capstan" && choice.board == "rp2040-zero"));
            assert!(choices
                .iter()
                .any(|choice| choice.id == "bobber" && choice.board == "rp2040-zero"));
            assert_eq!(
                decide_recovery(
                    Catalog::embedded(),
                    usb,
                    Some("capstan"),
                    Some("rp2040-zero"),
                    None
                ),
                expected
            );
        }
        assert_eq!(
            decide_recovery(
                Catalog::embedded(),
                Some((0x2E8A, 0x000A)),
                Some("capstan"),
                None,
                None
            ),
            expected
        );
        // The C3 board has no firmware, so its USB id never nominates a restore target.
        assert_eq!(
            decide_recovery(
                Catalog::embedded(),
                Some((0x303A, 0x1001)),
                None,
                None,
                None
            ),
            RecoveryDecision::Refuse(RecoveryRefusal::NoCandidate)
        );
        assert_eq!(
            decide_recovery(
                Catalog::embedded(),
                None,
                None,
                None,
                Some(&DeviceIdentity::legacy())
            ),
            RecoveryDecision::Proceed {
                product: 1,
                board: 1,
            }
        );
    }

    #[test]
    fn recovery_asks_when_several_products_could_be_on_the_port() {
        let catalog = two_products();
        let usb = Some((0x303A, 0x1001));
        assert!(
            matches!(decide_recovery(&catalog, usb, None, None, None), RecoveryDecision::Choose(options) if options.len() == 2)
        );
        assert_eq!(
            decide_recovery(&catalog, usb, Some("lamp"), None, None),
            RecoveryDecision::Proceed {
                product: 2,
                board: 1
            }
        );
    }
}
