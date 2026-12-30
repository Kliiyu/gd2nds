// SPDX-License-Identifier: MIT
//
// Script instances and the calls compiled GDScript makes into the scene
// tree. See gdds/script.h.

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "gdds/script.h"
#include "internal.h"

// The script instance of each node, or NULL.
static gd_object *instances[GD_MAX_NODES];

// Nodes with scripts, in the order _ready() runs: children before their
// parent, and siblings in tree order.
static uint16_t ready_order[GD_MAX_NODES];
static int ready_count;

// Time for the next frame's delta: the DS draws 60 frames a second, and
// 1/60 is not a whole number of 1/4096ths, so keep the remainder.
static uint32_t time_remainder;
fx32 gd__delta;

// ---------------------------------------------------------------------------
// Loading

static const gd_export *find_export(const gd_script_class *cls, const char *name)
{
    for (; cls != NULL; cls = cls->base)
    {
        for (int i = 0; i < cls->export_count; i++)
        {
            if (strcmp(cls->exports[i].name, name) == 0)
                return &cls->exports[i];
        }
    }
    return NULL;
}

bool gd__scripts_validate(const gd_scene_header *h, const char **message)
{
    const uint8_t *base = (const uint8_t *)h;
    const gd_node_desc *nodes = (const gd_node_desc *)(base + h->nodes_off);
    const gd_export_value *exports = (const gd_export_value *)(base + h->exports_off);
    uint32_t names_size = h->pixels_off - h->names_off;

    for (int i = 0; i < h->node_count; i++)
    {
        if (nodes[i].script != GD_NO_SCRIPT && nodes[i].script >= gd_script_class_count)
        {
            *message = "the scene names a script the ROM does not have; rebuild";
            return false;
        }
    }
    for (int i = 0; i < h->export_count; i++)
    {
        const gd_export_value *e = &exports[i];
        if (e->node >= h->node_count || nodes[e->node].script == GD_NO_SCRIPT ||
            e->name >= names_size || e->type > GD_VALUE_VECTOR2)
        {
            *message = "the scene has a bad exported value";
            return false;
        }
    }
    return true;
}

void gd__scripts_unload(void)
{
    for (int i = 0; i < GD_MAX_NODES; i++)
    {
        free(instances[i]);
        instances[i] = NULL;
    }
    ready_count = 0;
}

static void apply_export(const gd_export_value *e, const char *names)
{
    gd_object *obj = instances[e->node];
    const char *name = names + e->name;
    const gd_export *ex = find_export(obj->cls, name);
    // gd2nds only writes values for exports of the node's script, so a
    // mismatch means the ROM and scene come from different builds.
    if (ex == NULL || ex->type != e->type)
    {
        printf("error: %s has no exported %s\n", obj->cls->name, name);
        return;
    }
    uint8_t *field = (uint8_t *)obj + ex->offset;
    switch (e->type)
    {
        case GD_VALUE_BOOL:
            *(bool *)field = e->x != 0;
            break;
        case GD_VALUE_INT:
        case GD_VALUE_FLOAT:
            memcpy(field, &e->x, sizeof(int32_t));
            break;
        case GD_VALUE_VECTOR2:
        {
            gd_vector2 v = { e->x, e->y };
            memcpy(field, &v, sizeof(v));
            break;
        }
    }
}

bool gd__scripts_load(const gd_scene_header *h)
{
    const uint8_t *base = (const uint8_t *)h;
    const gd_node_desc *nodes = (const gd_node_desc *)(base + h->nodes_off);
    const gd_export_value *exports = (const gd_export_value *)(base + h->exports_off);
    const char *names = (const char *)(base + h->names_off);

    // Instances, with their variables' initial values, in tree order.
    for (int i = 0; i < h->node_count; i++)
    {
        if (nodes[i].script == GD_NO_SCRIPT)
            continue;
        const gd_script_class *cls = gd_script_classes[nodes[i].script];
        gd_object *obj = calloc(1, cls->size);
        if (obj == NULL)
        {
            gd__scripts_unload();
            return false;
        }
        obj->cls = cls;
        obj->node = i;
        instances[i] = obj;
        cls->init_vars(obj);
    }

    // Then the scene's values for exported variables, which Godot sets
    // after the script's constructor.
    for (int i = 0; i < h->export_count; i++)
        apply_export(&exports[i], names);

    // Children are ready before their parent. Nodes come in tree order, so
    // a node's subtree ends where a node that is not its descendant starts:
    // keep a stack of the open nodes, and close (make ready) each one when
    // a node that is not inside it arrives.
    static uint16_t stack[GD_MAX_NODES];
    int depth = 0;
    ready_count = 0;
    for (int i = 0; i <= h->node_count; i++)
    {
        uint16_t parent = i < h->node_count ? nodes[i].parent : GD_NO_PARENT;
        while (depth > 0 && (i == h->node_count || stack[depth - 1] != parent))
        {
            uint16_t done = stack[--depth];
            if (instances[done] != NULL)
                ready_order[ready_count++] = done;
        }
        if (i < h->node_count)
            stack[depth++] = i;
    }
    time_remainder = 0;
    gd__delta = FX_ONE / 60;
    return true;
}

void gd__scripts_ready(void)
{
    for (int i = 0; i < ready_count; i++)
    {
        gd_object *obj = instances[ready_order[i]];
        obj->cls->ready_vars(obj);
        if (obj->cls->ready != NULL)
            obj->cls->ready(obj);
    }
}

// ---------------------------------------------------------------------------
// The frame

void gd_scene_process(void)
{
    time_remainder += FX_ONE;
    fx32 delta = time_remainder / 60;
    time_remainder %= 60;
    gd__delta = delta;

    for (int i = 0; i < gd__node_count; i++)
    {
        gd_object *obj = instances[i];
        if (obj != NULL && obj->cls->physics_process != NULL)
            obj->cls->physics_process(obj, delta);
    }
    for (int i = 0; i < gd__node_count; i++)
    {
        gd_object *obj = instances[i];
        if (obj != NULL && obj->cls->process != NULL)
            obj->cls->process(obj, delta);
    }
}

// ---------------------------------------------------------------------------
// Nodes

void *gd_node_script(int node, const gd_script_class *cls)
{
    if (!gd__valid(node) || instances[node] == NULL)
        return NULL;
    for (const gd_script_class *c = instances[node]->cls; c != NULL; c = c->base)
    {
        if (c == cls)
            return instances[node];
    }
    return NULL;
}

bool gd_node_is_script(int node, const gd_script_class *cls)
{
    return gd_node_script(node, cls) != NULL;
}

int gd_node_get_parent(int node)
{
    return gd_node_parent(node);
}

static int find_child(int parent, const char *name, size_t len)
{
    for (int i = parent + 1; i < gd__node_count; i++)
    {
        const char *n = gd__nodes[i].name;
        if (gd__nodes[i].parent == parent && strncmp(n, name, len) == 0 && n[len] == '\0')
            return i;
    }
    return -1;
}

static int find_unique(const char *name, size_t len)
{
    for (int i = 0; i < gd__node_count; i++)
    {
        const char *n = gd__nodes[i].name;
        if ((gd__nodes[i].flags & GD_NODE_UNIQUE) && strncmp(n, name, len) == 0 &&
            n[len] == '\0')
            return i;
    }
    return -1;
}

int gd_node_get_node(int from, const char *path)
{
    int node = from;
    const char *p = path;
    while (gd__valid(node) && *p != '\0')
    {
        const char *end = strchr(p, '/');
        size_t len = end ? (size_t)(end - p) : strlen(p);
        if (len == 2 && p[0] == '.' && p[1] == '.')
            node = gd_node_parent(node);
        else if (len == 1 && p[0] == '.')
            ;
        else if (len > 1 && p[0] == '%')
            node = find_unique(p + 1, len - 1);
        else
            node = find_child(node, p, len);
        p = end ? end + 1 : p + len;
    }
    if (!gd__valid(node))
    {
        printf("error: node not found: \"%s\" (from \"%s\")\n", path, gd_node_name(from));
        return -1;
    }
    return node;
}

bool gd_node_is_node(int node)
{
    return gd__valid(node);
}

bool gd_node_is_canvas_item(int node)
{
    return gd__valid(node) && (gd__nodes[node].flags & GD_NODE_CANVAS_ITEM);
}

bool gd_node_is_node2d(int node)
{
    if (!gd__valid(node))
        return false;
    // Every type but the plain node is a Node2D so far.
    return gd__nodes[node].type != GD_TYPE_NODE;
}

bool gd_node_is_sprite2d(int node)
{
    return gd__valid(node) && gd__nodes[node].type == GD_TYPE_SPRITE2D;
}

bool gd_node_is_animated_sprite2d(int node)
{
    return gd__valid(node) && gd__nodes[node].type == GD_TYPE_ANIMATED_SPRITE2D;
}

bool gd_node_is_tile_map_layer(int node)
{
    return gd__valid(node) && gd__nodes[node].type == GD_TYPE_TILE_MAP_LAYER;
}

bool gd_node_is_camera2d(int node)
{
    return gd__valid(node) && gd__nodes[node].type == GD_TYPE_CAMERA2D;
}

gd_vector2 gd_node2d_get_position(int node)
{
    gd_transform t = gd_node_get_transform(node);
    return gd_v2(t.o_x, t.o_y);
}

void gd_node2d_set_position(int node, gd_vector2 v)
{
    gd_node_set_position(node, v.x, v.y);
}

gd_vector2 gd_node2d_get_global_position(int node)
{
    gd_transform t = gd__global_transform(node);
    return gd_v2(t.o_x, t.o_y);
}

void gd_node2d_translate(int node, gd_vector2 v)
{
    gd_vector2 p = gd_node2d_get_position(node);
    gd_node2d_set_position(node, gd_v2_add(p, v));
}

bool gd_canvas_item_is_visible(int node)
{
    return gd_node_is_visible(node);
}

void gd_canvas_item_set_visible(int node, bool v)
{
    gd_node_set_visible(node, v);
}

void gd_canvas_item_show(int node)
{
    gd_node_set_visible(node, true);
}

void gd_canvas_item_hide(int node)
{
    gd_node_set_visible(node, false);
}

bool gd_canvas_item_is_visible_in_tree(int node)
{
    // Worked out now, not as of the last frame, since scripts change
    // visibility between frames.
    if (!gd_node_is_canvas_item(node))
        return false;
    for (int n = node; n != -1 && gd_node_is_canvas_item(n); n = gd_node_parent(n))
    {
        if (!gd_node_is_visible(n))
            return false;
    }
    return true;
}

int32_t gd_canvas_item_get_z_index(int node)
{
    return gd__valid(node) ? gd__nodes[node].z_index : 0;
}

void gd_canvas_item_set_z_index(int node, int32_t v)
{
    if (!gd__valid(node))
        return;
    if (v < -4096 || v > 4096)
    {
        printf("error: z_index %ld is not between -4096 and 4096\n", (long)v);
        return;
    }
    gd__nodes[node].z_index = v;
}

bool gd_canvas_item_is_z_relative(int node)
{
    return gd__valid(node) && (gd__nodes[node].flags & GD_NODE_Z_RELATIVE);
}

void gd_canvas_item_set_z_relative(int node, bool v)
{
    if (!gd__valid(node))
        return;
    if (v)
        gd__nodes[node].flags |= GD_NODE_Z_RELATIVE;
    else
        gd__nodes[node].flags &= ~GD_NODE_Z_RELATIVE;
}

// ---------------------------------------------------------------------------
// print()

void gd_print_bool(bool v)
{
    fputs(v ? "true" : "false", stdout);
}

void gd_print_int(int32_t v)
{
    printf("%ld", (long)v);
}

// The shortest decimal that reads back as the same fixed-point number,
// with at least one decimal place, as Godot prints floats ("2.0", "0.1").
// Four places always do, since 0.0001 is under half of 1/4096.
void gd_print_float(fx32 v)
{
    if (v < 0)
        putchar('-');
    uint32_t u = v < 0 ? 0u - (uint32_t)v : (uint32_t)v;
    uint32_t frac = u & (FX_ONE - 1);
    uint32_t digits = 0, scale = 1;
    int places = 1;
    for (; places <= 4; places++)
    {
        scale *= 10;
        digits = (frac * scale + FX_ONE / 2) >> FX_SHIFT;
        if ((digits * FX_ONE + scale / 2) / scale == frac)
            break;
    }
    printf("%lu.%0*lu", (unsigned long)(u >> FX_SHIFT), places, (unsigned long)digits);
}

void gd_print_vector2(gd_vector2 v)
{
    putchar('(');
    gd_print_float(v.x);
    fputs(", ", stdout);
    gd_print_float(v.y);
    putchar(')');
}

void gd_print_str(const char *s)
{
    fputs(s, stdout);
}

static const char *type_name(int node)
{
    switch (gd__nodes[node].type)
    {
        case GD_TYPE_NODE2D: return "Node2D";
        case GD_TYPE_SPRITE2D: return "Sprite2D";
        case GD_TYPE_ANIMATED_SPRITE2D: return "AnimatedSprite2D";
        case GD_TYPE_TILE_MAP_LAYER: return "TileMapLayer";
        case GD_TYPE_CAMERA2D: return "Camera2D";
        default: return "Node";
    }
}

void gd_print_node(int node)
{
    if (!gd__valid(node))
        fputs("<null>", stdout);
    else
        printf("%s:<%s#%d>", gd__nodes[node].name, type_name(node), node);
}

void gd_print_end(void)
{
    putchar('\n');
}
