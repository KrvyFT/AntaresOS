#![no_std]
#![no_main]

extern crate alloc;

#[path = "../heap_checks.rs"]
mod heap_checks;

use alloc::string::String;

#[unsafe(no_mangle)]
fn main() -> i32 {
    heap_checks::check_heap();

    // Pass the heap buffer directly to SYS_WRITE to exercise its address check.
    let mut message = String::from("Test heap");
    message.push_str(" OK!\r\n");
    assert_eq!(antares_app::write(message.as_bytes()), message.len() as i32);
    0
}
