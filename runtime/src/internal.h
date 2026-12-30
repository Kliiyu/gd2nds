// SPDX-License-Identifier: MIT
//
// What the runtime's source files share with each other, but not with
// games: the node pool, and the hooks scene.c calls in script.c.

#ifndef GDDS_INTERNAL_H
#define GDDS_INTERNAL_H

#include "gdds/gdds.h"
#include "gdds/scene_format.h"

typedef struct {
    gd_transform local;
    gd_transform global;        // as of the last gd_scene_update()
    const char *name;           // points into the scene file
    uint16_t parent;            // GD_NO_PARENT for the root
    uint8_t type;               // GD_TYPE_*
    uint8_t flags;              // GD_NODE_*
    bool visible_in_tree;
    int16_t z_index;            // the node's own
    int16_t z_global;           // with its parents', as of the last update
} gd_node;

extern gd_node gd__nodes[GD_MAX_NODES];
extern int gd__node_count;

static inline bool gd__valid(int node)
{
    return node >= 0 && node < gd__node_count;
}

// parent * child: apply the child first, like Godot.
gd_transform gd__transform_mul(const gd_transform *p, const gd_transform *c);

// Fill the node pool from a scene file that has passed validation.
void gd__load_nodes(const gd_scene_header *h);

// Work out every node's global transform, visibility and z for drawing.
void gd__update_globals(void);

// The transform in the world now, worked out from the parents.
gd_transform gd__global_transform(int node);

// Check a new scene's scripts and exported values against the compiled
// classes. On failure, the message says why.
bool gd__scripts_validate(const gd_scene_header *h, const char **message);

// Free the current scene's script instances.
void gd__scripts_unload(void);

// Give the new scene's nodes their script instances, with their initial
// and exported values. The node pool is already loaded. False if out of
// memory, with no instances left.
bool gd__scripts_load(const gd_scene_header *h);

// Run @onready initializers and _ready(), children before parents.
void gd__scripts_ready(void);

// The length of the current frame, as _process() gets it.
extern fx32 gd__delta;

// ---------------------------------------------------------------------------
// camera.c

// Read the scene's cameras and make the first enabled one current. The
// node pool is already loaded. With no scene, there is no camera.
void gd__cameras_load(const gd_scene_header *h);

// Follow the current camera's node. Call once a frame, after the scripts
// and gd__update_globals().
void gd__camera_update(void);

// The point in the world at the top-left of the screen.
gd_vector2 gd__camera_origin(void);

// ---------------------------------------------------------------------------
// tilemap.c

// A layer's screen map: 64x32 tiles that the hardware wraps around, as two
// 32x32 blocks side by side. It holds the part of the layer on screen.
#define GD_SCREEN_MAP_SIZE (64 * 32)
extern uint16_t gd__screen_maps[GD_MAX_LAYERS][GD_SCREEN_MAP_SIZE];

void gd__layers_load(const gd_scene_header *h);

// Bring a layer's screen map up to date for its node being at (x, y) on
// screen, in pixels. True if the map changed and must go to VRAM.
bool gd__layer_stream(int layer, int x, int y);

// ---------------------------------------------------------------------------
// order.c

// Something with a place in the draw order: a tile layer or a sprite.
typedef struct {
    uint16_t node;
    int16_t z_index;            // added to the node's
    uint8_t index;              // of the layer or sprite
    bool is_layer;
} gd_draw_item;

#define GD_MAX_DRAW_ITEMS (GD_MAX_LAYERS + 128)
extern gd_draw_item gd__draw_items[GD_MAX_DRAW_ITEMS];
extern int gd__draw_count;

void gd__order_load(const gd_scene_header *h);

// Sort gd__draw_items front to back: by z, then later nodes first.
void gd__order_sort(void);

// Hands out DS priorities, walking the items front to back.
typedef struct {
    int priority;               // so far: 0 is the front
    bool has_layer;             // a layer has this priority already
    int layers;                 // drawn so far; the next one's BG number
} gd_priorities;

// The priority for a sprite or layer that comes next. Only call these for
// things that are on screen, since the DS has just four priorities.
int gd__sprite_priority(gd_priorities *p);
int gd__layer_priority(gd_priorities *p);

// ---------------------------------------------------------------------------
// scene.c

// Copy the frame's backgrounds to VRAM and the registers. Call in VBlank.
void gd__backgrounds_commit(void);

// ---------------------------------------------------------------------------
// input.c

// The buttons held this frame, as libnds's KEY_* bits.
void gd__input_update(uint32_t keys_held);

#endif // GDDS_INTERNAL_H
