#![no_std]
#![no_main]

mod batch;
mod board;
mod drivers;
mod panic_handler;
mod trap;

use cortex_m_rt::entry;

use crate::{
    board::{Board, CONSOLE_BAUD},
    drivers::console,
};

const BOOT_LOGO: &str = concat!(
    " A  N N TTT  A  RR  EEE  SS\r\n",
    "AAA NNN  T  AAA RR  EE  SS\r\n",
    "A A N N  T  A A R R EEE SS ",
);

#[entry]
fn main() -> ! {
    console::init_logger();

    let mut board = Board::init();
    trap::init_app_faults();

    log::info!("AntaresOS v{}\r\n{BOOT_LOGO}", env!("CARGO_PKG_VERSION"));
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
