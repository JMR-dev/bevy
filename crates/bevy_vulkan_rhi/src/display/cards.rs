//! The DRM card files that displays were taken over through.

use alloc::vec::Vec;
use core::ffi::CStr;
use std::os::fd::OwnedFd;

use ash::vk;

/// A display, named with the GPU that lists it.
type GpuDisplay = (vk::PhysicalDevice, vk::DisplayKHR);

/// Copies of card files, each kept open for the driver while the display
/// taken over through it is.
#[derive(Default)]
pub(crate) struct HeldCards(Vec<(GpuDisplay, OwnedFd)>);

impl HeldCards {
    /// Keeps `card` open until `display` is given back.
    pub(super) fn hold(&mut self, display: GpuDisplay, card: OwnedFd) {
        self.0.push((display, card));
    }

    /// Closes what was held for `display`, which was given back.
    pub(super) fn let_go(&mut self, display: GpuDisplay) {
        self.0.retain(|(held_for, _)| *held_for != display);
    }
}

/// Whether the driver that calls itself `driver_info` closes the card file a
/// display was taken over through when a display is given back. Every Mesa
/// driver does (`wsi_ReleaseDisplayEXT` in its `wsi_common_display.c`), and
/// starts that text with its name. Closing the file again could close one
/// another thread has opened since.
pub(super) fn driver_closes_cards(driver_info: &CStr) -> bool {
    driver_info.to_bytes().starts_with(b"Mesa ")
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use ash::vk::Handle;

    use super::*;

    fn display(raw: u64) -> GpuDisplay {
        (vk::PhysicalDevice::null(), vk::DisplayKHR::from_raw(raw))
    }

    /// Whether every copy of the socket `peer` is connected to is closed.
    fn is_closed(peer: &mut UnixStream) -> bool {
        match peer.read(&mut [0]) {
            Ok(count) => count == 0,
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::WouldBlock);
                false
            }
        }
    }

    /// Holds a copy of a socket for `display`, drops the original as a caller
    /// may, and returns the other end.
    fn hold_a_copy(held: &mut HeldCards, display: GpuDisplay) -> UnixStream {
        let (card, peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true).unwrap();
        held.hold(display, card.as_fd().try_clone_to_owned().unwrap());
        peer
    }

    #[test]
    fn a_card_stays_open_until_its_display_is_given_back() {
        let mut held = HeldCards::default();
        let mut first = hold_a_copy(&mut held, display(1));
        let mut second = hold_a_copy(&mut held, display(2));
        assert!(!is_closed(&mut first));
        held.let_go(display(1));
        assert!(is_closed(&mut first));
        assert!(!is_closed(&mut second));
        drop(held);
        assert!(is_closed(&mut second));
    }

    #[test]
    fn only_mesa_closes_cards_itself() {
        assert!(driver_closes_cards(c"Mesa 26.3.2 (LLVM 23.1.6)"));
        assert!(!driver_closes_cards(c"620.85.02"));
        assert!(!driver_closes_cards(c""));
    }
}
