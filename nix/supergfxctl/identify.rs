use supergfxctl::{error::GfxError, pci_device::Device};

fn main() -> Result<(), GfxError> {
    for device in Device::find()? {
        println!(
            "{} {} {}",
            device.dev_path().display(),
            device.pci_id(),
            if device.is_dgpu() { "display" } else { "audio" }
        );
    }
    Ok(())
}
