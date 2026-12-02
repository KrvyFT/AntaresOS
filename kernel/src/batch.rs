mod image;
mod loader;

use crate::{
    drivers::{console::ConsoleDriver, qspi::W25q64jv},
    trap,
};
use image::Image;
pub(crate) use image::ImageError;

pub(crate) const APP_START: u32 = 0x2406_0000;
pub(crate) const APP_END: u32 = 0x2407_f000;
pub(crate) const APP_STACK_TOP: u32 = 0x2408_0000;

pub fn _inspect(flash: &mut W25q64jv, console: &mut ConsoleDriver) {
    let result = (|| {
        let mut image = Image::open(flash)?;
        log::info!("AAPP: {} app(s)", image.app_count());
        console.wait_for_write();

        for index in 0..image.app_count() {
            let app = image.validate_app(index)?;
            log::info!("[{index}] {} entry={:#010x}", app.name(), app.entry());
            console.wait_for_write();

            for segment in app.segments() {
                log::info!(
                    "  dst={:#010x} src={:#x} file={} mem={} flags={:#x}",
                    segment.dst_addr,
                    segment.payload_offset,
                    segment.file_len,
                    segment.mem_len,
                    segment.flags,
                );
                console.wait_for_write();
            }
        }
        Ok::<(), image::ImageError>(())
    })();

    if let Err(error) = result {
        log::error!("AAPP error: {error:?}");
        console.wait_for_write();
    }
}

/// # Safety
/// Call in privileged Thread mode on MSP with SVC available.
/// The image must contain trusted apps that use basic exception frames.
pub(crate) unsafe fn run(
    flash: &mut W25q64jv,
    console: &mut ConsoleDriver,
) -> Result<(), ImageError> {
    let mut image = Image::open(flash)?;
    for index in 0..image.app_count() {
        // SAFETY: The app area is idle until run_app, which returns only
        // after the app has released it and restored the kernel context.
        let code = unsafe {
            let app = loader::load(&mut image, index)?;
            trap::run_app(app.entry, app.stack_top)
        };
        // Drain the app's output before queuing its status, even if logging is off.
        console.wait_for_write();
        match trap::take_app_fault() {
            Some((pc, cfsr)) => {
                const DACCVIOL: u32 = 1 << 1;
                const MMARVALID: u32 = 1 << 7;
                const UNDEFINSTR: u32 = 1 << 16;

                // MMARVALID 只表示故障地址有效，去掉它再匹配故障原因。
                let reason = match cfsr & !MMARVALID {
                    DACCVIOL => "MPU denied data access",
                    UNDEFINSTR => "undefined instruction",
                    _ => "unknown fault",
                };

                log::warn!("app[{index}] faulted: {reason} (pc={pc:#010x})");
            }
            None => {
                log::info!("app[{index}] exited: {code}");
            }
        }
        console.wait_for_write();
    }
    log::info!("Batch complete");
    Ok(())
}
