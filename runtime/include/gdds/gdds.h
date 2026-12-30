// SPDX-License-Identifier: MIT
//
// libgdds: the gd2nds runtime for Nintendo DS.
//
// gd2nds compiles every .tscn in a Godot project into a scene file in
// NitroFS. The runtime loads one scene at a time into a pool of nodes,
// works out each node's place on screen from its fixed-point transform
// every frame, and draws Sprite2D and AnimatedSprite2D nodes as hardware
// sprites, with affine matrices for rotation, scale and skew. TileMapLayer
// nodes are hardware backgrounds, and the current Camera2D scrolls it all.

#ifndef GDDS_H
#define GDDS_H

#include <stdbool.h>
#include <stdint.h>

#include "gdds/math.h"

#define GDDS_SCREEN_WIDTH  256
#define GDDS_SCREEN_HEIGHT 192

// Most nodes a scene can have. gd2nds checks this at build time.
#define GD_MAX_NODES 1024

// A 2D transform laid out like Godot's Transform2D: a point p maps to
// x * p.x + y * p.y + origin.
typedef struct {
    fx32 x_x, x_y;      // the x axis
    fx32 y_x, y_y;      // the y axis
    fx32 o_x, o_y;      // the origin (position)
} gd_transform;

// Set up the main engine for 2D sprites and the sub screen as a text console.
void gdds_init(void);

// Read the keys. Call at the start of each frame.
void gdds_frame_begin(void);

// Wait for VBlank, then copy shadow OAM, affine matrices and the tile
// layers' maps and scroll to the hardware. Call after gd_scene_update(), at the end of each frame.
void gdds_frame_end(void);

// Load a scene by its Godot path, such as "res://levels/one.tscn", from
// NitroFS (call nitroFSInit() first). Replaces the current scene. On
// failure the current scene stays and gd_scene_error() says why.
bool gd_scene_change(const char *res_path);

// Why the last gd_scene_change() failed.
const char *gd_scene_error(void);

// Advance animations, update the node tree's global transforms and the
// camera, then lay out every sprite and tile layer in z order for the next
// gdds_frame_end(). Call once a frame.
void gd_scene_update(void);

// Nodes are numbered in tree order, from 0 (the root).
int gd_scene_node_count(void);

// The first node with this name, or -1.
int gd_scene_find_node(const char *name);

const char *gd_node_name(int node);
int gd_node_parent(int node); // -1 for the root

// The transform relative to the parent, as in Godot's `transform`.
gd_transform gd_node_get_transform(int node);
void gd_node_set_transform(int node, gd_transform t);

// Position relative to the parent, as in Godot's `position`.
void gd_node_get_position(int node, fx32 *x, fx32 *y);
void gd_node_set_position(int node, fx32 x, fx32 y);

// The transform in the world, before the camera, as of the last gd_scene_update().
gd_transform gd_node_get_global_transform(int node);

// The node's own `visible`, and whether it shows, counting its parents.
bool gd_node_is_visible(int node);
void gd_node_set_visible(int node, bool visible);
bool gd_node_is_visible_in_tree(int node);

#endif // GDDS_H
