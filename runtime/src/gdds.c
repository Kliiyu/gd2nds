// SPDX-License-Identifier: MIT

#include <time.h>

#include <nds.h>

#include "gdds/gdds.h"
#include "internal.h"

void gdds_init(void)
{
    videoSetMode(MODE_0_2D);
    vramSetBankA(VRAM_A_MAIN_SPRITE);
    oamInit(&oamMain, SpriteMapping_1D_32, false);

    // The bottom screen shows a text console for logs.
    consoleDemoInit();

    // Godot seeds its random number generator at startup too.
    gd_math_seed((uint32_t)time(NULL));
}

void gdds_frame_begin(void)
{
    scanKeys();
    gd__input_update(keysHeld());
}

void gdds_frame_end(void)
{
    // Sprites only change while the screen is not drawing, so copy the
    // frame's sprites to OAM right as VBlank starts.
    swiWaitForVBlank();
    oamUpdate(&oamMain);
}
