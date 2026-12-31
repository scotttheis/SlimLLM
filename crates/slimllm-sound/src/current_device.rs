//! Which sound device to open, and whether an open stream is still on it.
//!
//! On Windows the real device is opened, never the stand-in "default device": opening that
//! one again after a headset was plugged out and in fails for good ("Cannot change thread
//! mode after it is set"). A real device says nothing when the default moves elsewhere, so
//! an open stream asks from time to time ([`Held::moved`]).

use cpal::traits::{DeviceTrait, HostTrait};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Output,
    Input,
}

impl Side {
    fn default(self, host: &cpal::Host) -> Option<cpal::Device> {
        match self {
            Self::Output => host.default_output_device(),
            Self::Input => host.default_input_device(),
        }
    }

    fn find(
        self,
        host: &cpal::Host,
        wanted: impl Fn(&cpal::Device) -> bool,
    ) -> Option<cpal::Device> {
        match self {
            Self::Output => host.output_devices().ok()?.find(wanted),
            Self::Input => host.input_devices().ok()?.find(wanted),
        }
    }
}

/// Keeps a stream open.
pub(crate) trait Held {
    /// Whether the sound now belongs on another device.
    fn moved(&self) -> bool {
        false
    }
}

/// A running stream and the device it was opened on.
pub(crate) struct Running {
    _stream: cpal::Stream,
    side: Side,
    wanted: String,
    id: Option<cpal::DeviceId>,
}

impl Running {
    pub(crate) fn new(
        stream: cpal::Stream,
        side: Side,
        wanted: &str,
        device: &cpal::Device,
    ) -> Self {
        tracing::info!(?side, device = name(device), "sound device opened");
        Self {
            _stream: stream,
            side,
            wanted: wanted.to_owned(),
            id: device.id().ok(),
        }
    }
}

impl Held for Running {
    fn moved(&self) -> bool {
        // Elsewhere the system moves the stream itself.
        if !cfg!(windows) {
            return false;
        }
        let now = select(&cpal::default_host(), self.side, &self.wanted);
        // Without any device there is nowhere to move to yet.
        now.and_then(|device| device.id().ok())
            .is_some_and(|id| self.id.as_ref() != Some(&id))
    }
}

/// The device called `wanted`, or the default one when it is empty or not connected.
pub(crate) fn select(host: &cpal::Host, side: Side, wanted: &str) -> Option<cpal::Device> {
    if !wanted.is_empty()
        && let Some(device) = side.find(host, |device| name(device) == wanted)
    {
        return Some(device);
    }
    let default = side.default(host)?;
    if !cfg!(windows) {
        return Some(default);
    }
    let id = default.id().ok()?;
    side.find(host, |device| device.id().is_ok_and(|other| other == id))
}

pub(crate) fn name(device: &cpal::Device) -> String {
    match device.description() {
        Ok(description) => description.name().to_owned(),
        Err(_) => device.to_string(),
    }
}
