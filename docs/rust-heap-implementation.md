# AntaresOS Rust 堆实现与主要代码改动

完整地址表、ELF 验收和真板记录见[原生堆与内存布局](native-heap-layout.md)。串口发送时序见 [DMA 调试](dma-panic.md)。

以提交 `1a2ae1f` 为阅读基准。本文从 `Box::new` 追到得到一块 RAM 的过程，再看布局、应用装载、DMA 和串口代码如何配合。

## 1. Box 的一次分配经过哪些代码

`Box::new(42u32)` 需要一个能保存 `u32` 的地址。Rust 的 `Layout` 描述这次请求的大小和对齐要求，`#[global_allocator]` 则指定分配请求交给哪个实现。AntaresOS 分别构建内核和应用 ELF，每个 ELF 各有一个全局分配器。两者把具体的空闲块管理交给相同的库 `linked_list_allocator`，项目自身负责选择内存区间、决定初始化时机，以及保证访问分配器时的独占性。

当前锁定的 `linked_list_allocator` 为 0.10.6。它把空闲块的大小和下一块的指针存放在空闲内存里。初始化先建立初始空闲块。分配时从链表开头找第一个能满足大小、对齐和拆分约束的块，剩余可用部分保留在链表里。释放时按地址把这块内存插回链表，并合并相邻的空闲块。例如连续的 A、B 两块都释放后，分配器可以把它们合成一块供下一次较大分配使用。若两个空闲块之间还有活对象，较大的申请仍可能失败，即使空闲字节总数够用。这就是碎片导致的容量损失。

## 2. 内核分配器

以下是 `kernel/src/heap.rs` 的完整实现。

```rust
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::RefCell,
    ptr::{self, NonNull},
};

use cortex_m::interrupt::{self, Mutex};
use linked_list_allocator::Heap;

struct KernelAllocator(Mutex<RefCell<Heap>>);

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator(Mutex::new(RefCell::new(Heap::empty())));

// SAFETY: All access to the free list is serialized on the single core by
// masking interrupts. NMI and HardFault handlers must never allocate.
unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        interrupt::free(|cs| {
            self.0
                .borrow(cs)
                .borrow_mut()
                .allocate_first_fit(layout)
                .map_or(ptr::null_mut(), NonNull::as_ptr)
        })
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        interrupt::free(|cs| {
            // SAFETY: GlobalAlloc callers supply a live allocation and its original layout.
            unsafe {
                self.0
                    .borrow(cs)
                    .borrow_mut()
                    .deallocate(NonNull::new_unchecked(ptr), layout)
            }
        })
    }
}

// SAFETY: Call once during startup, before any allocations.
pub(super) unsafe fn init() {
    unsafe extern "C" {
        static mut __heap_start: u8;
        static __heap_end: u8;
    }
    let start = &raw mut __heap_start;
    let size = (&raw const __heap_end).addr() - start.addr();
    interrupt::free(|cs| {
        // SAFETY: The linker reserves this entire range exclusively for the kernel heap.
        unsafe { ALLOCATOR.0.borrow(cs).borrow_mut().init(start, size) }
    });
}
```

- `struct KernelAllocator(...)` 把三个职责分开。`Heap` 记录空闲块，`RefCell` 管理对内部状态的可变借用，`cortex_m::interrupt::Mutex` 要求先拿到临界区令牌才可以访问它。
- `static ALLOCATOR` 在启动时已经存在，但初值 `Heap::empty()` 还没有可以分配的 RAM。复位代码先准备静态存储，内核 `main()` 再调用 `init()`，之后才初始化日志和板级驱动。
- `extern` 声明里的两个名字由链接器定义。这里的 `u8` 用于声明符号，`&raw` 只取地址。以当前布局计算，`0x2403_0000 - 0x2400_0000` 等于 192 KiB。代码把起点与长度交给 `Heap::init`。
- `alloc()` 和 `dealloc()` 都在 `interrupt::free` 里运行。即便只有一个核心，普通代码也可能在改链表时被中断，所以链表更新需要临界区。NMI 和 HardFault 路径必须避免分配，因为这层临界区屏蔽不了它们。
- `map_or(ptr::null_mut(), NonNull::as_ptr)` 将库的结果转换成 `GlobalAlloc` 要求的返回值。分配成功时返回地址，失败时返回空指针。释放时调用者要提供原本的指针和 `Layout`，因此 `NonNull::new_unchecked(ptr)` 可以依赖这项约定。

## 3. 应用分配器与启动

以下是 `apps/src/runtime/heap.rs` 的完整实现。

```rust
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    ptr::{self, NonNull},
};

use linked_list_allocator::Heap;

struct AppAllocator(UnsafeCell<Heap>);

// SAFETY: Each app runs on one thread. All interrupt and fault handlers
// belong to the kernel and use a separate allocator.
unsafe impl Sync for AppAllocator {}

#[global_allocator]
static ALLOCATOR: AppAllocator = AppAllocator(UnsafeCell::new(Heap::empty()));

// SAFETY: The execution model above gives each call exclusive heap access.
unsafe impl GlobalAlloc for AppAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { &mut *self.0.get() }
            .allocate_first_fit(layout)
            .map_or(ptr::null_mut(), NonNull::as_ptr)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: GlobalAlloc callers supply a live allocation and its original layout.
        unsafe { (*self.0.get()).deallocate(NonNull::new_unchecked(ptr), layout) }
    }
}

// SAFETY: Call once for each newly loaded image, before entering main.
pub(super) unsafe fn init() {
    unsafe extern "C" {
        static mut __heap_start: u8;
        static __heap_end: u8;
    }
    let start = &raw mut __heap_start;
    let size = (&raw const __heap_end).addr() - start.addr();
    // SAFETY: The linker reserves this range for the app heap until the app exits.
    unsafe { (*ALLOCATOR.0.get()).init(start, size) }
}
```

应用使用同一种 `Heap`，但通过 `UnsafeCell` 从共享静态变量取得内部可变状态。`get()` 返回裸指针，`&mut *self.0.get()` 是实际建立可变借用的位置。这里的安全前提是任一时刻只有当前应用的单线程访问这份链表，内核的中断和异常处理使用独立的堆。`unsafe impl Sync` 依赖这个前提，编译器不会替我们证明它。若未来允许同一个应用在多个可执行上下文中分配，这个实现需要重新设计同步。

应用进入 `main()` 前先经过 `apps/src/runtime.rs` 中的入口。

```rust
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.entry")]
extern "C" fn _start() -> ! {
    // SAFETY: The loader starts each fresh image exactly once at this entry.
    unsafe { heap::init() };
    let code = unsafe { main() };
    exit(code)
}
```

`no_mangle` 保留链接脚本认识的 `_start` 名称，`.text.entry` 决定它被排在应用代码区开头。每次装载先恢复该 ELF 的静态数据和零初始化区，再进入 `_start` 建立新链表。前一个应用异常退出时可能还有对象没有运行析构函数。内核收回整片应用区后，新应用用自己的边界重新初始化，此时没有旧对象需要逐个归还。复用区间本身不会清除所有旧字节。

## 4. 布局怎样传给链接器和打包器

`layout/stm32h743.rs` 中的 Rust 常量是地址来源。脚本运行在主机上，用 `OUT_DIR` 生成给链接器看的赋值文件。下面是 `layout/linker.rs` 的实现。

```rust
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
```

内核与应用的 `build.rs` 都调用这个函数。内核沿 `cortex-m-rt` 的 `link.x` 加载 `kernel/memory.x`，应用直接使用 `apps/link.x`。内核脚本里的 `RAM` 是 DTCM 的前 96 KiB，供启动时复制 `.data` 和清零 `.bss`。内核栈占用其后的 32 KiB，向量表的初始 MSP 为 `0x2002_0000`。内核堆需要固定的 AXI SRAM 范围，直接由两个地址符号标出。

```ld
_stack_end = ORIGIN(MSP);
_stack_start = ORIGIN(MSP) + LENGTH(MSP);
__heap_start = KERNEL_HEAP_START;
__heap_end = RESERVED_START;
__sheap = __heap_start;
```

应用堆则要等应用静态数据放好后才知道起点。

```ld
    __heap_start = ALIGN(ADDR(.bss) + SIZEOF(.bss), 16);
    __heap_end = ORIGIN(APP) + LENGTH(APP);
    ASSERT(__heap_start + 32 <= __heap_end, "application needs at least 32 bytes of heap")
```

`ADDR(.bss) + SIZEOF(.bss)` 取的是紧接在 `.bss` 之后的地址，`ALIGN(..., 16)` 将它向上对齐。`__heap_end` 是固定的 `0x2407_F000`，上面留给应用栈。断言把预留给分配器的最小空间设为 32 字节。两条赋值只定义符号，没有为整片堆添加 `PT_LOAD`，所以应用镜像无需保存空闲堆的字节。

打包器 `tools/pack/src/elf.rs` 和内核 `kernel/src/batch.rs` 改为从 `antares-layout` 读地址。打包器检查每个 `PT_LOAD` 的目标范围，内核装载器按记录复制文件字节，并清零 `mem_len - file_len` 对应的尾部。原有 `AAPP`／`KAPP` v1 的读取兼容性由现有镜像解析器保留。

## 5. panic DMA 为什么要单独放置

静态区迁到 DTCM 后，DMA1 无法读取随普通 `.bss` 一起移动的缓冲区。现在用 Rust 属性选择输入段，再由 `kernel/memory.x` 把它收进位于 AXI SRAM 的 `.dma` 输出段。

```rust
const PANIC_CAPACITY: usize = 512;
#[repr(C, align(32))]
struct PanicBuffer {
    bytes: [u8; PANIC_CAPACITY],
    len: usize,
}

#[unsafe(link_section = ".dma.panic")]
static mut PANIC_BUFFER: MaybeUninit<PanicBuffer> = MaybeUninit::uninit();
```

```ld
SECTIONS
{
    .dma (NOLOAD) : ALIGN(32)
    {
        *(.dma .dma.*)
        . = ALIGN(32);
    } > DMA
}
```

`NOLOAD` 段没有由常规启动流程复制或清零的初值。代码因此把缓冲区声明为 `MaybeUninit<PanicBuffer>`，等到准备处理 panic 时再原地清零。下面这段在把裸指针转换为普通可变引用**之前**完成初始化。

```rust
    let buffer = (&raw mut PANIC_BUFFER).cast::<PanicBuffer>();
    // SAFETY: The ready flag grants exclusive access. NOLOAD storage needs explicit
    // initialization and all fields accept zero. Clear it in place to spare the panic stack.
    let buffer = unsafe {
        buffer.write_bytes(0, 1);
        &mut *buffer
    };
```

`write_bytes(0, 1)` 中的 `1` 指一个 `PanicBuffer` 大小的对象。这个类型的字段允许全零，清零后可以创建可变引用，并把 `len` 当作当前已写入字节数。32 字节对齐便于按缓存行维护缓冲区。启用 D-Cache 时，发送前清理对应缓存，让 DMA 看到 CPU 刚写出的内容。固定缓冲区让这条诊断路径在堆耗尽时也有空间可用。

## 6. 启动 Logo 如何按行输出

同一个提交也重写了 `kernel/src/main.rs` 中的启动 Logo。

```rust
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
```

`ROWS` 每个整数表示一行，每组五个位表示一个字符在该行的五个像素，组与组之间留一空列。内层循环从高位向低位检查每一列，置位就写方块，否则写空格。`▓` 在 UTF-8 中占 3 字节，41 列加 CRLF 的最坏情况是 125 字节，低于串口的单消息 128 字节上限。缓冲区用 `heapless::String`，每行写好后进队列并复用，内核无需为 Logo 分配堆空间。调用方先检查 INFO 日志级别，因为 Logo 本身走 `console::try_write`，这条接口不会自动按日志级别过滤。

## 7. 测试代码在检查什么

`apps/src/heap_checks.rs` 专门检查同一个分配器的几个运行行为。

```rust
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
```

- `Box::new(Aligned(47))` 分配一个对齐要求为 128 字节的对象，地址对 128 取余应为零。
- `resize(buffer.capacity(), 0x5a)` 先用满已拿到的空间。`try_reserve_exact` 的参数是要在当前长度基础上额外容纳多少元素，因此下一次申请的目标容量至少是当前长度的两倍。
- 容量请求失败后检查旧字节仍完整，然后 `drop(buffer)`。随后再申请上一次成功的大小，验证释放后确实可再次分配。末尾也检查仍然存活的 `marker`。

`apps/src/bin/03heap.rs` 把这组检查接到板上的应用入口。

```rust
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
```

`message.as_bytes()` 直接借用堆上的字符串缓冲区。运行时把指针和长度交给 `sys_write`，内核检验范围后将字节加入串口队列。应用检查返回值是否等于字节数，成功后返回 0。真板诊断依次运行两份相同的堆测试、一次预期的 MPU 故障和第三份堆测试，三份堆测试均成功。这里验证了重新装载后的分配器状态、出错后继续运行，以及堆上的字节能经过现有系统调用。

## 8. 修改了什么，用来做什么

| 文件 | 做了什么 | 作用 |
| --- | --- | --- |
| `kernel/src/heap.rs` · `apps/src/runtime/heap.rs` | 分别接入 Rust 全局分配器 | 内核和用户应用都可使用 `Box`、`Vec`、`String` |
| `kernel/src/main.rs` · `apps/src/runtime.rs` | 入口初始化堆，内核逐行输出启动 Logo | 首次使用前建立链表，并让启动图案适配串口消息容量 |
| `layout/` · 两个 `build.rs` · Cargo 清单和锁文件 | 共享板级常量，生成链接器赋值并记录依赖 | 保持编译、链接、打包与内核校验使用同一份边界 |
| `kernel/memory.x` · `apps/link.x` | 配置静态区、栈、堆边界和 DMA 段 | 避免分区重叠，应用堆容量随静态段大小变化 |
| `kernel/src/batch.rs` · `tools/pack/src/elf.rs` | 改用共享的应用地址 | 让 QSPI 镜像校验和板上装载认可相同范围 |
| `kernel/src/drivers/console/panic_dma.rs` | 将缓冲区移到 AXI 并在使用前初始化 | 保留 DMA1 可访问的 panic 输出 |
| `apps/src/heap_checks.rs` · `apps/src/bin/03heap.rs` | 检验高对齐、扩容、耗尽、释放复用和串口写入 | 给原生堆提供可重复运行的板上验收路径 |
