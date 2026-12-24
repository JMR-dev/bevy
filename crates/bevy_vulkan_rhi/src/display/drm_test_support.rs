//! Finds a GPU's DRM card and its connected connectors through sysfs, for
//! the DRM display tests.

use std::fs::{self, File};
use std::path::Path;

const DRM_CLASS: &str = "/sys/class/drm";

/// Why no card could be used: the test skips with it.
#[derive(Debug)]
pub(crate) struct NoCard(pub(crate) String);

/// Opens the DRM card of the GPU from `vendor` and lists the connector IDs
/// of its connected connectors.
pub(crate) fn connected_connectors(vendor: u32) -> Result<(File, Vec<u32>), NoCard> {
    let card = find_card(vendor)?;
    let node = Path::new("/dev/dri").join(&card);
    let file = File::open(&node).map_err(|error| NoCard(format!("{}: {error}", node.display())))?;
    let connectors = connectors_of(&card)?;
    if connectors.is_empty() {
        return Err(NoCard(format!("{card} has no connected connector")));
    }
    Ok((file, connectors))
}

/// The name of the first card, such as `card1`, whose PCI vendor is `vendor`.
fn find_card(vendor: u32) -> Result<String, NoCard> {
    let wanted = format!("0x{vendor:04x}");
    entries()?
        .into_iter()
        .filter(|name| name.starts_with("card") && !name.contains('-'))
        .find(|name| read(&format!("{name}/device/vendor")).as_deref() == Some(wanted.as_str()))
        .ok_or_else(|| NoCard(format!("no DRM card from vendor {wanted}")))
}

/// The connector IDs of `card`'s connectors whose status is `connected`.
fn connectors_of(card: &str) -> Result<Vec<u32>, NoCard> {
    let prefix = format!("{card}-");
    Ok(entries()?
        .into_iter()
        .filter(|name| name.starts_with(&prefix))
        .filter(|name| read(&format!("{name}/status")).as_deref() == Some("connected"))
        .filter_map(|name| read(&format!("{name}/connector_id"))?.parse().ok())
        .collect())
}

fn entries() -> Result<Vec<String>, NoCard> {
    let listing =
        fs::read_dir(DRM_CLASS).map_err(|error| NoCard(format!("{DRM_CLASS}: {error}")))?;
    Ok(listing
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect())
}

/// A sysfs attribute under the DRM class, trimmed; `None` if unreadable.
fn read(attribute: &str) -> Option<String> {
    let text = fs::read_to_string(Path::new(DRM_CLASS).join(attribute)).ok()?;
    Some(text.trim().to_owned())
}
