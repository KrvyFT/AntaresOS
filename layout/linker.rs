use crate::*;

pub fn generate_linker_symbols() {
    use std::{env, fs, path::PathBuf};

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let script = format!(
        "FLASH_START = {FLASH_START:#x}; FLASH_SIZE = {FLASH_SIZE:#x};\n\
         DTCM_START = {DTCM_START:#x}; MSP_BOTTOM = {MSP_BOTTOM:#x}; MSP_TOP = {MSP_TOP:#x};\n\
         KERNEL_HEAP_START = {KERNEL_HEAP_START:#x};\n\
         RESERVED_START = {RESERVED_START:#x};\n\
         DMA_START = {DMA_START:#x};\n\
         APP_START = {APP_START:#x};\n\
         APP_END = {APP_END:#x};\n\
         APP_STACK_TOP = {APP_STACK_TOP:#x};\n"
    );
    fs::write(out.join("stm32h743.x"), script).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
}
