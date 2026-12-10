// SPDX-License-Identifier: MIT

#include <nds.h>

#include "gdds/gdds.h"

void gdds_init(void)
{
    videoSetMode(MODE_0_2D);
    vramSetBankA(VRAM_A_MAIN_SPRITE);
    oamInit(&oamMain, SpriteMapping_1D_32, false);

    // The bottom screen shows a text console for logs.
    consoleDemoInit();
}

void gdds_frame_begin(void)
{
    swiWaitForVBlank();
    scanKeys();
}

void gdds_frame_end(void)
{
    oamUpdate(&oamMain);
}
