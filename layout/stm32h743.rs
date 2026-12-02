#![cfg_attr(target_os = "none", no_std)]

// Only host build scripts generate linker inputs.
#[cfg(not(target_os = "none"))]
pub mod linker;

pub const FLASH_START: u32 = 0x0800_0000;
pub const FLASH_SIZE: u32 = 512 * 1024;
pub const DTCM_START: u32 = 0x2000_0000;
pub const MSP_BOTTOM: u32 = DTCM_START + 96 * 1024;
pub const MSP_TOP: u32 = MSP_BOTTOM + 32 * 1024;

// AXI SRAM partitions in ascending address order. The MPU maps APP through PSP.
pub const KERNEL_HEAP_START: u32 = 0x2400_0000;
pub const RESERVED_START: u32 = KERNEL_HEAP_START + 192 * 1024;
pub const DMA_START: u32 = RESERVED_START + 128 * 1024;
pub const APP_START: u32 = DMA_START + 64 * 1024;
pub const APP_END: u32 = APP_START + 124 * 1024;
pub const APP_STACK_TOP: u32 = APP_END + 4 * 1024;

const _: () = assert!(APP_STACK_TOP == KERNEL_HEAP_START + 512 * 1024);
