use alloc::{boxed::Box, vec::Vec};
use core::hint::black_box;

#[repr(align(128))]
struct Aligned(u8);

pub fn check_heap() {
    let marker = black_box(Box::new(Aligned(47)));
    assert_eq!((&*marker as *const Aligned).addr() % 128, 0);

    // Fill each reservation before doubling it. try_reserve_exact then asks
    // the allocator for a larger buffer and leaves the old one intact on OOM.
    let mut buffer = Vec::<u8>::new();
    buffer.try_reserve_exact(256).unwrap();
    loop {
        buffer.resize(buffer.capacity(), 0x5a);
        if buffer.try_reserve_exact(buffer.len()).is_err() {
            break;
        }
    }
    let filled = buffer.len();
    assert!(buffer.iter().all(|&byte| byte == 0x5a));
    drop(buffer);

    // A buffer of the last successful size must fit again after drop.
    let mut reused = Vec::<u8>::new();
    reused.try_reserve_exact(filled).unwrap();
    reused.resize(filled, 0xa5);
    assert_eq!(black_box(&reused)[filled - 1], 0xa5);
    assert_eq!(marker.0, 47);
}
