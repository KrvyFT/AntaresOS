INCLUDE stm32h743.x

MEMORY
{
    FLASH (rx) : ORIGIN = FLASH_START, LENGTH = FLASH_SIZE
    RAM   (rw) : ORIGIN = DTCM_START, LENGTH = MSP_BOTTOM - DTCM_START
    MSP   (rw) : ORIGIN = MSP_BOTTOM, LENGTH = MSP_TOP - MSP_BOTTOM
    DMA   (rw) : ORIGIN = DMA_START, LENGTH = APP_START - DMA_START
}

_stack_end = ORIGIN(MSP);
_stack_start = ORIGIN(MSP) + LENGTH(MSP);
__heap_start = KERNEL_HEAP_START;
__heap_end = RESERVED_START;
__sheap = __heap_start;

/* DMA1 cannot access DTCM. The panic writer initializes its own buffer. */
SECTIONS
{
    .dma (NOLOAD) : ALIGN(32)
    {
        *(.dma .dma.*)
        . = ALIGN(32);
    } > DMA
}
