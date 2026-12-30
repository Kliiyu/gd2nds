// SPDX-License-Identifier: MIT
//
// The node tree: the node pool, transforms and visibility. Nothing here
// touches DS hardware, so the host can build it for tests.

#include <string.h>

#include "gdds/gdds.h"
#include "gdds/scene_format.h"
#include "internal.h"

gd_node gd__nodes[GD_MAX_NODES];
int gd__node_count;

static const gd_transform identity = { FX_ONE, 0, 0, FX_ONE, 0, 0 };

// parent * child: apply the child first, like Godot.
gd_transform gd__transform_mul(const gd_transform *p, const gd_transform *c)
{
    gd_transform r;
    r.x_x = gd_fmul(p->x_x, c->x_x) + gd_fmul(p->y_x, c->x_y);
    r.x_y = gd_fmul(p->x_y, c->x_x) + gd_fmul(p->y_y, c->x_y);
    r.y_x = gd_fmul(p->x_x, c->y_x) + gd_fmul(p->y_x, c->y_y);
    r.y_y = gd_fmul(p->x_y, c->y_x) + gd_fmul(p->y_y, c->y_y);
    r.o_x = gd_fmul(p->x_x, c->o_x) + gd_fmul(p->y_x, c->o_y) + p->o_x;
    r.o_y = gd_fmul(p->x_y, c->o_x) + gd_fmul(p->y_y, c->o_y) + p->o_y;
    return r;
}

void gd__load_nodes(const gd_scene_header *h)
{
    const uint8_t *base = (const uint8_t *)h;
    const gd_node_desc *descs = (const gd_node_desc *)(base + h->nodes_off);
    const char *names = (const char *)(base + h->names_off);
    gd__node_count = h->node_count;
    for (int i = 0; i < gd__node_count; i++)
    {
        const gd_node_desc *d = &descs[i];
        gd_node *n = &gd__nodes[i];
        n->local = (gd_transform){ d->a, d->b, d->c, d->d, d->tx, d->ty };
        n->global = n->local;
        n->name = names + d->name;
        n->parent = d->parent;
        n->type = d->type;
        n->flags = d->flags;
        n->visible_in_tree = true;
        n->z_index = d->z_index;
        n->z_global = 0;
    }
}

// Godot's CANVAS_ITEM_Z_MIN and CANVAS_ITEM_Z_MAX.
#define Z_LIMIT 4096

// Godot places a 2D node relative to its parent only when the parent is 2D
// too; a plain Node starts the chain again. The same goes for visibility
// and z_index.
void gd__update_globals(void)
{
    for (int i = 0; i < gd__node_count; i++)
    {
        gd_node *n = &gd__nodes[i];
        if (!(n->flags & GD_NODE_CANVAS_ITEM))
        {
            n->global = identity;
            n->visible_in_tree = true;
            n->z_global = 0;
            continue;
        }
        const gd_node *p = NULL;
        if (n->parent != GD_NO_PARENT && (gd__nodes[n->parent].flags & GD_NODE_CANVAS_ITEM))
            p = &gd__nodes[n->parent];

        n->global = p ? gd__transform_mul(&p->global, &n->local) : n->local;
        n->visible_in_tree = (n->flags & GD_NODE_VISIBLE) && (p == NULL || p->visible_in_tree);
        int z = n->z_index;
        if (p != NULL && (n->flags & GD_NODE_Z_RELATIVE))
            z += p->z_global;
        n->z_global = z < -Z_LIMIT ? -Z_LIMIT : z > Z_LIMIT ? Z_LIMIT : z;
    }
}

gd_transform gd__global_transform(int node)
{
    if (!gd__valid(node) || !(gd__nodes[node].flags & GD_NODE_CANVAS_ITEM))
        return identity;
    gd_transform t = gd__nodes[node].local;
    for (int p = gd__nodes[node].parent;
         p != GD_NO_PARENT && (gd__nodes[p].flags & GD_NODE_CANVAS_ITEM);
         p = gd__nodes[p].parent)
        t = gd__transform_mul(&gd__nodes[p].local, &t);
    return t;
}

int gd_scene_node_count(void)
{
    return gd__node_count;
}

int gd_scene_find_node(const char *name)
{
    for (int i = 0; i < gd__node_count; i++)
    {
        if (strcmp(gd__nodes[i].name, name) == 0)
            return i;
    }
    return -1;
}

const char *gd_node_name(int node)
{
    return gd__valid(node) ? gd__nodes[node].name : "";
}

int gd_node_parent(int node)
{
    if (!gd__valid(node) || gd__nodes[node].parent == GD_NO_PARENT)
        return -1;
    return gd__nodes[node].parent;
}

gd_transform gd_node_get_transform(int node)
{
    return gd__valid(node) ? gd__nodes[node].local : identity;
}

void gd_node_set_transform(int node, gd_transform t)
{
    if (gd__valid(node))
        gd__nodes[node].local = t;
}

void gd_node_get_position(int node, fx32 *x, fx32 *y)
{
    gd_transform t = gd_node_get_transform(node);
    *x = t.o_x;
    *y = t.o_y;
}

void gd_node_set_position(int node, fx32 x, fx32 y)
{
    if (gd__valid(node))
    {
        gd__nodes[node].local.o_x = x;
        gd__nodes[node].local.o_y = y;
    }
}

gd_transform gd_node_get_global_transform(int node)
{
    return gd__valid(node) ? gd__nodes[node].global : identity;
}

bool gd_node_is_visible(int node)
{
    return gd__valid(node) && (gd__nodes[node].flags & GD_NODE_VISIBLE);
}

void gd_node_set_visible(int node, bool visible)
{
    if (!gd__valid(node))
        return;
    if (visible)
        gd__nodes[node].flags |= GD_NODE_VISIBLE;
    else
        gd__nodes[node].flags &= ~GD_NODE_VISIBLE;
}

bool gd_node_is_visible_in_tree(int node)
{
    return gd__valid(node) && gd__nodes[node].visible_in_tree;
}
