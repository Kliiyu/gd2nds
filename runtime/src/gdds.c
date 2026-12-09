// SPDX-License-Identifier: MIT

#include <nds.h>

#include "gdds/gdds.h"

#define GD_MAX_SPRITES 128
#define GD_MAX_GRAPHICS 256

typedef struct {
    uint16_t frame;
    uint16_t timer;
    bool playing;
} gd_sprite_state;

static const gd_scene *current_scene;
static uint16_t *vram_gfx[GD_MAX_GRAPHICS];
static gd_sprite_state sprite_state[GD_MAX_SPRITES];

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

static SpriteSize shape_size(int w, int h)
{
    switch ((w << 8) | h)
    {
        case (8 << 8) | 8:   return SpriteSize_8x8;
        case (16 << 8) | 16: return SpriteSize_16x16;
        case (32 << 8) | 32: return SpriteSize_32x32;
        case (64 << 8) | 64: return SpriteSize_64x64;
        case (16 << 8) | 8:  return SpriteSize_16x8;
        case (32 << 8) | 8:  return SpriteSize_32x8;
        case (32 << 8) | 16: return SpriteSize_32x16;
        case (64 << 8) | 32: return SpriteSize_64x32;
        case (8 << 8) | 16:  return SpriteSize_8x16;
        case (8 << 8) | 32:  return SpriteSize_8x32;
        case (16 << 8) | 32: return SpriteSize_16x32;
        case (32 << 8) | 64: return SpriteSize_32x64;
        default:             return SpriteSize_8x8; // gd2nds never emits others
    }
}

bool gd_scene_load(const gd_scene *scene)
{
    if (scene->sprite_count > GD_MAX_SPRITES || scene->graphic_count > GD_MAX_GRAPHICS)
        return false;

    // DMA reads main RAM directly, past the CPU cache, so flush first.
    // Never memcpy into VRAM: it may write single bytes, which VRAM ignores.
    DC_FlushRange(scene->palette, scene->palette_count * 2);
    dmaCopy(scene->palette, SPRITE_PALETTE, scene->palette_count * 2);

    for (int i = 0; i < scene->graphic_count; i++)
    {
        const gd_graphic *g = &scene->graphics[i];
        vram_gfx[i] = oamAllocateGfx(&oamMain, shape_size(g->shape_w, g->shape_h),
                                     SpriteColorFormat_256Color);
        if (vram_gfx[i] == NULL)
            return false;
        size_t bytes = g->shape_w * g->shape_h;
        DC_FlushRange(g->pixels, bytes);
        dmaCopy(g->pixels, vram_gfx[i], bytes);
    }

    for (int i = 0; i < scene->sprite_count; i++)
    {
        const gd_sprite_desc *d = &scene->sprites[i];
        sprite_state[i].frame = d->start_frame;
        sprite_state[i].timer = 0;
        sprite_state[i].playing = d->playing;
    }

    current_scene = scene;
    return true;
}

void gd_scene_update(void)
{
    const gd_scene *scene = current_scene;
    if (scene == NULL)
        return;

    for (int i = 0; i < scene->sprite_count; i++)
    {
        const gd_sprite_desc *d = &scene->sprites[i];
        gd_sprite_state *st = &sprite_state[i];
        const gd_frame *f = &d->frames[st->frame];

        // Advance the animation.
        if (st->playing && f->ticks > 0 && ++st->timer >= f->ticks)
        {
            st->timer = 0;
            if (st->frame + 1 < d->frame_count)
                st->frame++;
            else if (d->looping)
                st->frame = 0;
            else
                st->playing = false;
            f = &d->frames[st->frame];
        }

        const gd_graphic *g = &scene->graphics[f->graphic];
        int x = d->x + f->dx;
        int y = d->y + f->dy;

        // The hardware flips the whole OAM shape, not just the image, so a
        // padded image would jump sideways. Move the shape back by the padding.
        if (d->flip_h)
            x -= g->shape_w - g->width;
        if (d->flip_v)
            y -= g->shape_h - g->height;

        // OAM y is 8 bits and wraps, so hide sprites that are fully off screen.
        bool hide = x <= -g->shape_w || x >= GDDS_SCREEN_WIDTH ||
                    y <= -g->shape_h || y >= GDDS_SCREEN_HEIGHT;

        // On the DS a lower OAM slot draws on top; in Godot a later node does.
        int slot = scene->sprite_count - 1 - i;
        oamSet(&oamMain, slot, x, y, 0, 0, shape_size(g->shape_w, g->shape_h),
               SpriteColorFormat_256Color, vram_gfx[f->graphic], -1, false, hide,
               d->flip_h, d->flip_v, false);
    }
}
