#![no_std]
#![no_main]

mod batch;
mod board;
mod drivers;
mod heap;
mod panic_handler;
mod trap;

use cortex_m_rt::entry;

use crate::{
    board::{Board, CONSOLE_BAUD},
    drivers::console,
};

fn print_boot_logo() -> Result<(), console::WriteError> {
    const WIDTH: usize = 41;
    const BLOCK: char = '▓';
    // Each group of five bits is a letter, with one blank column between letters.
    const ROWS: [u64; 5] = [
        0b01110_0_10001_0_11111_0_01110_0_11110_0_11111_0_01111,
        0b10001_0_11001_0_00100_0_10001_0_10001_0_10000_0_10000,
        0b11111_0_10101_0_00100_0_11111_0_11110_0_11110_0_01110,
        0b10001_0_10011_0_00100_0_10001_0_10010_0_10000_0_00001,
        0b10001_0_10001_0_00100_0_10001_0_10001_0_11111_0_11110,
    ];

    // Reserve enough UTF-8 bytes for a full row of blocks plus CRLF.
    let mut line = heapless::String::<{ WIDTH * BLOCK.len_utf8() + 2 }>::new();

    for row in ROWS {
        line.clear();
        for column in (0..WIDTH).rev() {
            let pixel = if row & (1 << column) != 0 { BLOCK } else { ' ' };
            line.push(pixel).map_err(|_| console::WriteError::TooLong)?;
        }
        line.push_str("\r\n")
            .map_err(|_| console::WriteError::TooLong)?;
        console::try_write(line.as_bytes())?;
    }

    Ok(())
}

#[entry]
fn main() -> ! {
    // SAFETY: cortex-m-rt enters main once, after initializing static storage.
    unsafe { heap::init() };
    console::init_logger();

    let mut board = Board::init();
    trap::init_app_faults();

    if log::log_enabled!(log::Level::Info) {
        log::info!("AntaresOS v{}", env!("CARGO_PKG_VERSION"));
        if let Err(error) = print_boot_logo() {
            log::warn!("Could not queue boot logo: {error:?}");
        }
    }
    log::info!("MCU STM32H743VGT6 (Cortex-M7), QSPI W25Q64JV");
    log::info!(
        "Console USART1 {CONSOLE_BAUD} baud, log {}",
        log::max_level()
    );
    log::info!("AntaresOS booted");
    board.led.set_low();
    board.console.wait_for_write();
    board.led.set_high();

    // SAFETY: Boot is in privileged Thread mode on MSP. The batch image
    // is provisioned with trusted apps that use the basic exception frame.
    let result = unsafe { batch::run(&mut board.flash, &mut board.console) };
    if let Err(error) = result {
        log::error!("AAPP error: {error:?}");
    }
    board.console.wait_for_write();

    loop {
        core::hint::spin_loop();
    }
}
