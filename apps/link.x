ENTRY(_start)

INCLUDE stm32h743.x

MEMORY
{
    APP   (rwx) : ORIGIN = APP_START, LENGTH = APP_END - APP_START
    STACK (rw)  : ORIGIN = APP_END, LENGTH = APP_STACK_TOP - APP_END
}

PHDRS
{
    code PT_LOAD FLAGS(5); /* Read and execute */
    data PT_LOAD FLAGS(6); /* Read and write */
}

SECTIONS
{
    .text ORIGIN(APP) :
    {
        KEEP(*(.text.entry))
        *(.text .text.*)
    } > APP :code

    .rodata :
    {
        *(.rodata .rodata.*)
    } > APP :code

    .ARM.extab :
    {
        *(.ARM.extab .ARM.extab.*)
    } > APP :code

    .ARM.exidx :
    {
        *(.ARM.exidx .ARM.exidx.*)
    } > APP :code

    .data : ALIGN(8)
    {
        *(.data .data.*)
    } > APP :data

    .bss (NOLOAD) : ALIGN(8)
    {
        *(.bss .bss.*)
        *(COMMON)
    } > APP :data

    /* Address symbols reserve the remaining image space without adding a PT_LOAD. */
    __heap_start = ALIGN(ADDR(.bss) + SIZEOF(.bss), 16);
    __heap_end = ORIGIN(APP) + LENGTH(APP);
    ASSERT(__heap_start + 32 <= __heap_end, "application needs at least 32 bytes of heap")

    /* The kernel initializes the PT_LOAD segments and sets PSP before entry. */
    __user_stack_bottom = ORIGIN(STACK);
    __user_stack_top = ORIGIN(STACK) + LENGTH(STACK);
    ASSERT((_start & ~1) == ORIGIN(APP), "user entry must start at APP origin")
}
