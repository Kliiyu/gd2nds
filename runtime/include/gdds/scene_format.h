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
#define GD_SCENE_VERSION 3

#define GD_NO_PARENT 0xFFFF
#define GD_NO_SCRIPT 0xFFFF

// gd_node_desc.type
#define GD_TYPE_NODE               0 // anything gd2nds has no runtime type for yet
#define GD_TYPE_NODE2D             1
#define GD_TYPE_SPRITE2D           2
#define GD_TYPE_ANIMATED_SPRITE2D  3
#define GD_TYPE_TILE_MAP_LAYER     4 // and the older TileMap
#define GD_TYPE_CAMERA2D           5

// gd_node_desc.flags
#define GD_NODE_VISIBLE     (1 << 0) // the node's own `visible`
#define GD_NODE_CANVAS_ITEM (1 << 1) // has a 2D transform and visibility
#define GD_NODE_UNIQUE      (1 << 2) // can be found as %Name
#define GD_NODE_Z_RELATIVE  (1 << 3) // z_index adds to the parent's

// gd_sprite_desc.flags
#define GD_SPRITE_FLIP_H  (1 << 0)
#define GD_SPRITE_FLIP_V  (1 << 1)
#define GD_SPRITE_PLAYING (1 << 2)
#define GD_SPRITE_LOOPING (1 << 3)

// The DS's main engine has four background layers, and each scrolling
// tile layer takes one.
#define GD_MAX_LAYERS  4
#define GD_MAX_CAMERAS 16

// Background VRAM: the first 16 KB hold the layers' screen maps, and the
// tiles gd2nds planned follow, up to the end of the 128 KB bank.
#define GD_BG_TILES_START 0x4000
#define GD_BG_TILES_MAX   (0x20000 - GD_BG_TILES_START)

// gd_layer_desc.flags
#define GD_LAYER_256_COLORS (1 << 0)

// gd_camera_desc.flags
#define GD_CAMERA_ENABLED          (1 << 0)
#define GD_CAMERA_FIXED_TOP_LEFT   (1 << 1) // anchor_mode; else drag center
#define GD_CAMERA_LIMIT_ENABLED    (1 << 2)
#define GD_CAMERA_LIMIT_SMOOTHED   (1 << 3)
#define GD_CAMERA_SMOOTHING        (1 << 4) // position_smoothing_enabled
#define GD_CAMERA_DRAG_HORIZONTAL  (1 << 5)
#define GD_CAMERA_DRAG_VERTICAL    (1 << 6)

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
    uint8_t layer_count;
    uint8_t camera_count;
    uint16_t bg_palette_count;  // at least 1: entry 0 is the clear colour
    uint32_t layers_off;
    uint32_t cameras_off;
    uint32_t bg_palette_off;
    uint32_t bg_tiles_off;      // copied as is to GD_BG_TILES_START
    uint32_t maps_off;          // where the tiles end and the maps start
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
    int16_t z_index;
    uint16_t reserved;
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

// One background's worth of tiles: a TileMapLayer, or one layer of a TileMap.
typedef struct {
    uint32_t map_offset;        // from maps_off, in bytes
    uint16_t node;
    int16_t z_index;            // added to the node's: a TileMap layer's own
    int16_t x, y;               // the map's top-left, in 8x8 tiles from the node
    uint16_t width, height;     // in 8x8 tiles
    uint8_t tile_base;          // BGxCNT tile base, in 16 KB steps
    uint8_t flags;              // GD_LAYER_*
    uint16_t reserved;
} gd_layer_desc;

typedef struct {
    uint16_t node;
    uint16_t flags;             // GD_CAMERA_*
    int32_t offset_x, offset_y; // 20.12, like the rest unless noted
    int32_t limit[4];           // left, top, right, bottom, in whole pixels
    int32_t smoothing_speed;
    int32_t drag_margin[4];     // left, top, right, bottom, 0 to 1
    int32_t drag_offset_x, drag_offset_y; // -1 to 1
} gd_camera_desc;

_Static_assert(sizeof(gd_scene_header) == 80, "scene header layout");
_Static_assert(sizeof(gd_node_desc) == 36, "node layout");
_Static_assert(sizeof(gd_sprite_desc) == 12, "sprite layout");
_Static_assert(sizeof(gd_frame) == 8, "frame layout");
_Static_assert(sizeof(gd_graphic) == 12, "graphic layout");
_Static_assert(sizeof(gd_export_value) == 16, "export value layout");
_Static_assert(sizeof(gd_layer_desc) == 20, "layer layout");
_Static_assert(sizeof(gd_camera_desc) == 56, "camera layout");

#endif // GDDS_SCENE_FORMAT_H
