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

// Work out every node's global transform and visibility for drawing.
void gd__update_globals(void);

// The transform on screen now, worked out from the parents.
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

// The buttons held this frame, as libnds's KEY_* bits.
void gd__input_update(uint32_t keys_held);

#endif // GDDS_INTERNAL_H
