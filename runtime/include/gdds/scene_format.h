// SPDX-License-Identifier: MIT
//
// The scene file gd2nds writes into NitroFS (scenes/<path>.scn), after
// LZ77 decompression. It is read in place, so these structs must match
// crates/gd2nds/src/scene_bin.rs byte for byte. All fields are
// little-endian, like the DS, and every section starts 4-byte aligned.

#ifndef GDDS_SCENE_FORMAT_H
#define GDDS_SCENE_FORMAT_H

#include <stdint.h>

#define GD_SCENE_MAGIC   "GDSC"
#define GD_SCENE_VERSION 2

#define GD_NO_PARENT 0xFFFF
#define GD_NO_SCRIPT 0xFFFF

// gd_node_desc.type
#define GD_TYPE_NODE               0 // anything gd2nds has no runtime type for yet
#define GD_TYPE_NODE2D             1
#define GD_TYPE_SPRITE2D           2
#define GD_TYPE_ANIMATED_SPRITE2D  3

// gd_node_desc.flags
#define GD_NODE_VISIBLE     (1 << 0) // the node's own `visible`
#define GD_NODE_CANVAS_ITEM (1 << 1) // has a 2D transform and visibility
#define GD_NODE_UNIQUE      (1 << 2) // can be found as %Name

// gd_sprite_desc.flags
#define GD_SPRITE_FLIP_H  (1 << 0)
#define GD_SPRITE_FLIP_V  (1 << 1)
#define GD_SPRITE_PLAYING (1 << 2)
#define GD_SPRITE_LOOPING (1 << 3)

typedef struct {
    char magic[4];
    uint16_t version;
    uint16_t node_count;
    uint16_t sprite_count;
    uint16_t frame_count;
    uint16_t graphic_count;
    uint16_t palette_count;
    uint8_t vram_step_shift;    // log2 of the sprite tile step: 5 to 8
    uint8_t vram_banks;         // 1: bank A, 2: banks A and B
    uint16_t export_count;
    // Byte offsets from the start of the file.
    uint32_t nodes_off;
    uint32_t sprites_off;
    uint32_t frames_off;
    uint32_t graphics_off;
    uint32_t palette_off;
    uint32_t names_off;
    uint32_t pixels_off;
    uint32_t exports_off;
    uint32_t total_size;
} gd_scene_header;

// One node, in tree order: parents before their children.
typedef struct {
    // Local transform in 20.12 fixed point, as Godot's Transform2D:
    // x axis (a, b), y axis (c, d), origin (tx, ty).
    int32_t a, b, c, d, tx, ty;
    uint16_t parent;            // index of the parent, or GD_NO_PARENT
    uint8_t type;               // GD_TYPE_*
    uint8_t flags;              // GD_NODE_*
    uint16_t name;              // offset into the names section
    uint16_t script;            // index into gd_script_classes, or GD_NO_SCRIPT
} gd_node_desc;

typedef struct {
    uint16_t node;              // the node that places this sprite
    uint16_t first_frame;       // index into the frames section
    uint16_t frame_count;
    uint16_t start_frame;
    uint8_t flags;              // GD_SPRITE_*
    uint8_t reserved;
    uint16_t reserved2;
} gd_sprite_desc;

typedef struct {
    uint16_t graphic;           // index into the graphics section
    int16_t dx, dy;             // the image's top-left, from the node
    uint16_t ticks;             // 60 Hz frames to show it; 0 = forever
} gd_frame;

typedef struct {
    uint32_t pixel_offset;      // from pixels_off
    uint32_t vram_offset;       // from the start of sprite VRAM, planned by gd2nds
    uint8_t shape_w, shape_h;   // the OAM shape, such as 32x32
    uint8_t width, height;      // the image inside it, from the top-left
} gd_graphic;

// A value the scene gives a script's exported variable. It is applied
// after the script's own initial values, as in Godot.
typedef struct {
    uint16_t node;
    uint16_t name;              // the variable, as an offset into the names section
    uint8_t type;               // GD_VALUE_* from gdds/script.h
    uint8_t reserved;
    uint16_t reserved2;
    int32_t x;                  // bool, int or float; a Vector2's x
    int32_t y;                  // a Vector2's y
} gd_export_value;

_Static_assert(sizeof(gd_scene_header) == 56, "scene header layout");
_Static_assert(sizeof(gd_node_desc) == 32, "node layout");
_Static_assert(sizeof(gd_sprite_desc) == 12, "sprite layout");
_Static_assert(sizeof(gd_frame) == 8, "frame layout");
_Static_assert(sizeof(gd_graphic) == 12, "graphic layout");
_Static_assert(sizeof(gd_export_value) == 16, "export value layout");

#endif // GDDS_SCENE_FORMAT_H
