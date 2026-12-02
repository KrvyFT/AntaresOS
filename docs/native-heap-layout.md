# AntaresOS 原生堆与单应用内存布局

AntaresOS 在 STM32H743 上为内核和当前应用各接入一个 Rust 全局分配器，支持 `Box`、`Vec` 和 `String`。内核堆从启动起持续可用，应用堆在每次装载后重新建立。批处理仍在同一片 SRAM 中逐个运行应用，内核在应用退出或发生可恢复故障后接管，再装载下一项。

## 1. 划分片上内存

表中的结束地址是区域的上界，该地址本身不属于该区域。Flash 容量是项目为内核配置的链接范围。

| 区域 | 起始地址 | 结束地址 | 容量 | 用途 |
| --- | --- | --- | ---: | --- |
| 片内 Flash | `0x0800_0000` | `0x0808_0000` | 512 KiB | 内核向量表、代码、只读数据和 `.data` 初值 |
| DTCM 内核静态区 | `0x2000_0000` | `0x2001_8000` | 96 KiB | 内核 `.data` 和 `.bss` |
| DTCM 内核栈 | `0x2001_8000` | `0x2002_0000` | 32 KiB | MSP 从上界向低地址增长 |
| AXI 内核堆 | `0x2400_0000` | `0x2403_0000` | 192 KiB | 跨应用存活的内核动态分配 |
| AXI 预留区 | `0x2403_0000` | `0x2405_0000` | 128 KiB | 后续扩展预留 |
| AXI DMA 区 | `0x2405_0000` | `0x2406_0000` | 64 KiB | DMA1 可访问的 panic 缓冲区 |
| AXI 应用区 | `0x2406_0000` | `0x2407_F000` | 124 KiB | 当前应用的代码、静态数据和堆 |
| AXI 应用栈 | `0x2407_F000` | `0x2408_0000` | 4 KiB | PSP 从上界向低地址增长 |

DTCM 留给 CPU 频繁访问的静态数据和内核栈。链接器给静态数据配置独立的 96 KiB 区域，使超出容量的静态段在构建时暴露。内核堆占用固定 AXI 区间，分配器可用容量与应用大小无关。单列预留区和 DMA 区，也让后续扩展可以从明确的边界开始。

应用区和应用栈合计 128 KiB，起点按 128 KiB 对齐，能继续使用现有的一条 Cortex-M MPU 区域。入口指令位于 `0x2406_0000`，ELF 入口地址的最低位表示 Thumb 状态。应用栈顶仍为 `0x2408_0000`。 [内存常量](../layout/stm32h743.rs) · [MPU 配置](../kernel/src/trap.rs)

## 2. 从一份定义驱动链接和装载

`antares-layout` 把板级内存常量集中在一个本地 Cargo crate。内核和主机打包器通过 Cargo 依赖直接读取这些常量。内核与应用的 `build.rs` 则在主机上调用布局库，为各自的 `OUT_DIR` 生成 `stm32h743.x`。两个链接脚本通过 `INCLUDE` 引入该文件，再用同一组数值定义各自的区域和符号。

这样，调整板级地址时，链接得到的段地址、打包器认可的地址以及内核装载时检查的边界来自同一份定义。布局库在裸机目标下使用 `no_std`，生成链接脚本的代码只在主机构建。Cargo 依赖也让 rust-analyzer 可以沿依赖图解析布局源码，修复了原先跨包使用 `#[path]` 导致的模块报错。 [布局包](../layout/Cargo.toml) · [链接文件生成](../layout/linker.rs) · [内核构建脚本](../kernel/build.rs) · [应用构建脚本](../apps/build.rs)

### 内核启动与 DMA

[cortex-m-rt 的启动流程](architecture.md#代码结构与启动流程)从向量表取得初始 MSP `0x2002_0000`，将 `.data` 初值从 Flash 复制到 DTCM，并清零 DTCM 中的 `.bss`。随后进入内核 `main`，在日志和板级初始化前调用 `heap::init()`。堆分配器的静态状态已由启动代码准备好，堆区本身由分配器按链接符号提供的地址初始化。 [内核链接布局](../kernel/memory.x) · [内核入口](../kernel/src/main.rs)

panic 缓冲区通过 `.dma.panic` 输入段放入 AXI SRAM 的 `.dma` 输出段，因为 DMA1 无法读取 DTCM。缓冲区保持 32 字节对齐，便于按 Cortex-M7 的缓存行维护数据。输出段使用 `NOLOAD`，panic 处理程序在使用前原地清零缓冲区。启用 D-Cache 时，程序在启动 DMA 前清理缓存，使 DMA 可以从 SRAM 读到刚格式化的消息。普通串口队列和 panic 缓冲区都使用固定存储，堆耗尽时仍能用于诊断。 [panic DMA 实现](../kernel/src/drivers/console/panic_dma.rs) · [DMA 调试文档](dma-panic.md)

### 应用堆为什么紧跟在静态段后

`apps/link.x` 将 `__heap_start` 设为 `.bss` 结束地址向上取整到 16 字节的结果，将 `__heap_end` 设为 `0x2407_F000`。静态段越小，剩余的堆越大。4 KiB 栈预先从应用区划出，链接时检查静态段边界，并要求至少留下 32 字节堆空间，以满足当前分配器的初始化约束。对于请求更高对齐的对象，分配器还会按该对象的 `Layout` 另行选取地址。

应用堆只有起止符号，没有为堆生成加载段。ELF 的 `PT_LOAD` 记录应装载的代码和数据，`.bss` 可表现为内存大小超过文件大小的段尾，由内核清零。空闲堆空间无需在 QSPI 镜像中占用字节，也无需在装载时整体复制或清零。 [应用链接脚本](../apps/link.x) · [ELF 打包校验](../tools/pack/src/elf.rs) · [应用装载器](../kernel/src/batch/loader.rs)

## 3. 接入 Rust 分配器

`Box`、`Vec` 和 `String` 来自 Rust 的 `alloc`，它们通过二进制的 `#[global_allocator]` 申请和释放内存。内核和应用的实现都使用 `linked_list_allocator::Heap` 管理空闲区间。分配时按 `Layout` 的大小和对齐要求寻找第一个可用区间，释放后把空间交还给空闲链表。底层分配失败返回空指针，调用方可用 `Vec::try_reserve` 或 `try_reserve_exact` 处理错误。堆总容量也会受到对象对齐、空闲块分布和分配器元数据的影响。

| | 内核堆 | 应用堆 |
| --- | --- | --- |
| 初始化 | 内核 `main` 入口初始化一次 | 每个新装载的应用由 `_start` 在调用应用 `main()` 前初始化 |
| 地址来源 | 链接器符号，固定 192 KiB | 链接器符号，随应用静态段大小变化 |
| 并发保护 | `interrupt::free` 配合 `Mutex<RefCell<Heap>>` | 用 `UnsafeCell<Heap>`，依赖单应用、单线程且异常处理使用内核堆 |
| 生命周期 | 从内核启动起，分配按对象生命周期释放 | 当前应用独占，装载下一应用时整片区域交给新应用 |

内核在修改空闲链表时屏蔽可屏蔽中断，防止单核心上中断重入分配器。NMI 和 HardFault 无法用这个临界区约束，所以这两条路径必须避免分配。应用在非特权模式运行，按单线程模型取得堆的独占访问，无需执行关中断指令。若将来给同一应用引入多线程，这个独占访问前提也要重新建立。 [内核分配器](../kernel/src/heap.rs) · [应用分配器](../apps/src/runtime/heap.rs)

## 4. 从装载应用到复用堆

1. 打包器检查应用 ELF 的加载段落在 `[0x2406_0000, 0x2407_F000)`，并校验 Thumb 入口位于可执行段。内核也在装载前检查镜像和目标地址。保留 AAPP v1 和 KAPP v1 的读取兼容性，因此已有镜像仍按原来的元数据装载。
2. 内核从 QSPI 复制段中有文件数据的部分，并清零静态段的零初始化尾部。随后设置 PSP，用现有启动流程进入应用 `_start`。
3. 新应用的 `_start` 用链接符号重新建立空闲链表，再执行 `main()`。`03heap` 把堆上 `String` 的字节直接交给 `antares_app::write`，由现有 `sys_write` 检查地址范围并将消息放入串口队列。应用堆位于现有的用户 SRAM 范围内，因此这一条路径同样适用于堆上的数据。
4. 应用正常返回时，运行时通过 `sys_exit` 交还控制权。应用触发可恢复的 MPU 故障时，则经异常处理返回内核。下一次装载会恢复新应用的静态状态并重新初始化它的堆，批处理无需追踪或逐一释放旧应用留下的对象。这里的重建负责恢复分配器状态，空闲堆区可能仍含旧字节。

[批处理循环](../kernel/src/batch.rs) · [镜像解析](../kernel/src/batch/image.rs) · [应用运行时](../apps/src/runtime.rs) · [系统调用分发](../kernel/src/trap.rs)

## 5. 关键代码讲解

### 从 Rust 常量生成链接器输入

构建脚本实际调用的是同一个函数。下面省略了将常量格式化为链接器赋值语句的代码。

```rust
let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
// script 中包含 APP_START、APP_END 等链接器符号的赋值。
fs::write(out.join("stm32h743.x"), script).unwrap();
println!("cargo:rustc-link-search={}", out.display());
```

`build.rs` 在主机上运行。它把 `stm32h743.x` 写进当前包的构建输出目录，再让链接器能够找到这个文件。在目标端，Rust 代码通过 `antares_layout::APP_START` 等常量访问同一组值。这样应用的段布局和打包器的地址校验就能跟着一次边界修改一起更新。 [生成函数](../layout/linker.rs)

### 链接器计算应用堆边界

```ld
__heap_start = ALIGN(ADDR(.bss) + SIZEOF(.bss), 16);
__heap_end = ORIGIN(APP) + LENGTH(APP);
ASSERT(__heap_start + 32 <= __heap_end, "application needs at least 32 bytes of heap")
```

第一行将 `.bss` 的首地址加上段大小，得到静态存储的末尾，再向上对齐。第二行把应用区的上界作为堆的独占上界，也就是栈的起点。最后一行把“静态段太大，堆无法初始化”提前变成链接错误。这里的符号赋值只给出地址，链接器无需为它们生成一段堆数据。 [应用链接脚本](../apps/link.x)

### 把链接地址交给分配器

内核和应用的 `heap::init()` 都用以下两行计算可管理的内存。

```rust
let start = &raw mut __heap_start;
let size = (&raw const __heap_end).addr() - start.addr();
```

`__heap_start` 和 `__heap_end` 由链接器提供。Rust 中的外部符号声明让代码可以取它们的地址。这里取到的是地址本身，两个地址相减才是字节数。随后 `Heap::init(start, size)` 在这片内存里建立初始空闲块，之后的分配和释放就可以修改空闲链表。

内核的 `alloc()` 将整个链表操作包进临界区。

```rust
interrupt::free(|cs| {
    self.0
        .borrow(cs)
        .borrow_mut()
        .allocate_first_fit(layout)
        .map_or(ptr::null_mut(), NonNull::as_ptr)
})
```

`cs` 证明当前处于临界区。拿到 `Mutex` 内部的 `RefCell` 后，`borrow_mut()` 提供本次操作所需的可变借用。链表找到合适的块时，`NonNull::as_ptr` 把它转换为 Rust 全局分配器接口要求的裸指针，失败时则返回空指针。释放路径也在临界区内运行，把指针和该分配原有的 `Layout` 传回 `Heap::deallocate`。

应用用 `UnsafeCell<Heap>` 取得同样的可变访问，并通过 `unsafe impl Sync` 允许分配器放在共享静态变量中。这行声明的正确性依赖运行模型。任一时刻只有一个应用线程操作该链表，异常处理使用独立的内核分配器，所以应用的 `alloc()` 和 `dealloc()` 可以直接访问堆。 [内核分配器](../kernel/src/heap.rs) · [应用分配器](../apps/src/runtime/heap.rs)

### 在应用入口初始化，再运行用户代码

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

`no_mangle` 保留链接脚本引用的 `_start` 名称，`.text.entry` 让链接脚本将入口放在应用代码区开头。内核在进入该函数之前已经复制应用的初始化数据并清零加载段尾部，因此 `heap::init()` 可以从该镜像初始的分配器状态开始。先建堆再调用 `main()`，应用从第一行起就可以使用 `Box` 等分配类型。最后用 `exit(code)` 把 `main()` 的返回值送回内核。 [应用入口](../apps/src/runtime.rs) · [段装载](../kernel/src/batch/loader.rs)

### 测试为什么要填满 Vec 再扩容

```rust
loop {
    buffer.resize(buffer.capacity(), 0x5a);
    if buffer.try_reserve_exact(buffer.len()).is_err() {
        break;
    }
}
```

`try_reserve_exact` 的参数是相对于当前长度需要增加多少元素。每次先填满已有容量，再要求增加当前长度那么多元素，就会实际请求更大的缓冲区。失败后，测试检查原数据还在，再 `drop(buffer)` 并申请一块等大的空间，验证释放后的空间可以再次分配。应用末尾用 `write(message.as_bytes())` 直接传入堆上字符串的切片，让测试同时覆盖系统调用的用户地址检查。 [堆测试逻辑](../apps/src/heap_checks.rs) · [堆测试应用](../apps/src/bin/03heap.rs)

## 6. 验收结果与复查

| 验收项 | 已观察到的结果 |
| --- | --- |
| 主机构建与 ELF | debug、release 均完成构建。初始 MSP 为 `0x2002_0000`，panic DMA 缓冲区位于 `0x2405_0000`。应用加载段的上界未超过各自的堆起点。刻意把剩余堆压到 32 字节以下会触发链接错误。 |
| 旧镜像兼容性 | 使用新内核的镜像解析器在主机上检查原 AAPP v1 和 KAPP v1，两种镜像各有三个应用通过校验。 |
| STM32H743 堆测试 | 诊断固件在内核验证 `Box`、128 字节高对齐分配、`Vec` 扩容、耗尽报告与释放后复用，并输出堆上的 `String`。同一份 `03heap` 连续运行两次，随后运行 MPU 故障应用，再运行第三次 `03heap`。三次堆测试均打印 `Test heap OK!` 并返回 `0`。 |
| STM32H743 串口与 DMA | 诊断固件主动触发 panic 后，串口收到完整的 DMA panic 消息。随后正式 release 固件和默认四应用镜像烧录校验通过，复位后记录了预期 MPU 故障、后续应用成功和 `Batch complete`。 |
| 布局 crate 调整 | 在上述真板验收后复查了 Cargo 构建、四应用打包和 rust-analyzer 诊断。原布局模块的 `E0583` 在工作区扫描中消失。 |

在仓库根目录运行以下命令可复查构建、镜像和链接边界。检查应用时，用 `VirtAddr + MemSiz` 计算每个 `LOAD` 段的上界，再与 `__heap_start` 比较。复查 release 时，将 ELF 路径中的 `debug` 换成 `release`。

```sh
make build pack-apps QSPI_IMAGE=/tmp/antares-apps-debug.img
make build pack-apps PROFILE=release QSPI_IMAGE=/tmp/antares-apps-release.img

readelf -x .vector_table target/thumbv7em-none-eabihf/debug/antares-os
readelf -W -S -s target/thumbv7em-none-eabihf/debug/antares-os
readelf -W -h -l -s target/thumbv7em-none-eabihf/debug/03heap
```

[原生堆验收记录](architecture.md#原生堆验收2026-12-02) · [堆测试程序](../apps/src/bin/03heap.rs) · [分配器测试逻辑](../apps/src/heap_checks.rs) · [项目构建与烧录](../README.md)

## 7. 修改了什么，用来做什么

| 修改位置 | 修改了什么 | 用来做什么 |
| --- | --- | --- |
| [layout/Cargo.toml](../layout/Cargo.toml)、[stm32h743.rs](../layout/stm32h743.rs)、[linker.rs](../layout/linker.rs) | 新增板级布局 crate、地址常量和主机端生成函数 | 让链接器、内核、打包器共享边界，并让 rust-analyzer 按 Cargo 依赖解析源码 |
| [kernel/build.rs](../kernel/build.rs)、[apps/build.rs](../apps/build.rs) | 构建时生成并提供 `stm32h743.x` | 让两个链接脚本读取同一份板级地址 |
| [kernel/memory.x](../kernel/memory.x) | 划分 DTCM 静态区与 MSP 栈，导出内核堆符号，定义 AXI DMA 段 | 固定内核静态存储、栈、堆和 DMA 的各自边界 |
| [apps/link.x](../apps/link.x) | 将应用静态段与 PSP 栈分区，导出应用堆符号并检查最小剩余堆 | 让小应用获得更多堆空间，并在静态段过大时给出链接错误 |
| [kernel/src/heap.rs](../kernel/src/heap.rs)、[kernel/src/main.rs](../kernel/src/main.rs) | 新增内核全局分配器，在内核入口初始化 | 为内核提供带临界区保护的动态分配 |
| [apps/src/runtime/heap.rs](../apps/src/runtime/heap.rs)、[apps/src/runtime.rs](../apps/src/runtime.rs) | 新增应用全局分配器，在 `_start` 中初始化 | 让每个新装载的应用以自己的堆状态运行 |
| [kernel/src/batch.rs](../kernel/src/batch.rs)、[tools/pack/src/elf.rs](../tools/pack/src/elf.rs) | 把分散的装载范围常量改为共享布局常量 | 让主机 ELF 校验和板上装载采用同样的范围 |
| [panic_dma.rs](../kernel/src/drivers/console/panic_dma.rs) | 将固定缓冲区迁入 `.dma.panic`，使用前原地初始化 | 在静态区迁入 DTCM 后保持 DMA1 可读，并保留独立的 panic 输出路径 |
| [03heap.rs](../apps/src/bin/03heap.rs)、[heap_checks.rs](../apps/src/heap_checks.rs) | 新增堆测试应用和分配检查 | 验证对齐、扩容、耗尽报告、释放复用以及从堆直接向串口输出 |
| [根 Cargo.toml](../Cargo.toml)、[内核清单](../kernel/Cargo.toml)、[应用清单](../apps/Cargo.toml)、[打包器清单](../tools/pack/Cargo.toml)和两份锁文件 | 登记布局 crate、分配器依赖和 `03heap` 目标 | 让 Cargo 按各目标的实际依赖构建，并固定已解析的版本 |
| [README](../README.md)、[架构说明](architecture.md)、[批处理实现](batch-implementation.md)、[批处理教程](chapter-2-batch-system.md)、[DMA 调试](dma-panic.md) | 同步布局、运行步骤、测试应用和验收记录 | 便于按当前实现构建、阅读源码和复查结果 |
