// SPDX-License-Identifier: MIT
//
// libgdds: the gd2nds runtime for Nintendo DS.
//
// Milestone 2 loads a scene's sprites, which gd2nds converts at build time
// into the constant tables below, and animates them. The scene tree, nodes
// and script support described in the architecture plan build on top of this.

#ifndef GDDS_H
#define GDDS_H

#include <stdbool.h>
#include <stdint.h>

#define GDDS_SCREEN_WIDTH  256
#define GDDS_SCREEN_HEIGHT 192

// One converted image in DS tile order.
typedef struct {
    const uint8_t *pixels;     // shape_w * shape_h bytes, 8 bits per pixel
    uint8_t shape_w, shape_h;  // the OAM shape, such as 32x32
    uint8_t width, height;     // the real image inside it
} gd_graphic;

typedef struct {
    uint16_t graphic;          // index into gd_scene.graphics
    int16_t dx, dy;            // top-left relative to the node position
    uint16_t ticks;            // 60 Hz frames to show it; 0 = forever
} gd_frame;

typedef struct {
    int16_t x, y;              // the node's position on screen
    const gd_frame *frames;
    uint16_t frame_count, start_frame;
    bool flip_h, flip_v, playing, looping;
} gd_sprite_desc;

typedef struct {
    const uint16_t *palette;
    uint16_t palette_count;
    const gd_graphic *graphics;
    uint16_t graphic_count;
    const gd_sprite_desc *sprites;
    uint16_t sprite_count;
} gd_scene;

// Set up the main engine for 2D sprites and the sub screen as a text console.
void gdds_init(void);

// Wait for VBlank and refresh the input state. Call once per frame.
void gdds_frame_begin(void);

// Copy shadow OAM to the hardware. Call after all sprites are set.
void gdds_frame_end(void);

// Copy the palette and graphics to VRAM. Returns false if VRAM is full.
bool gd_scene_load(const gd_scene *scene);

// Advance animations and write every sprite to shadow OAM. Call once a frame.
void gd_scene_update(void);

#endif // GDDS_H
