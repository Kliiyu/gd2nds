// SPDX-License-Identifier: MIT
//
// Host test for runtime/src/script.c: script instances, exported values,
// _ready order, get_node() and print(). It stands in for scene.c with a
// small node pool. crates/gd2nds/tests/runtime.rs builds and runs it and
// checks what it prints.

#include <stdio.h>
#include <string.h>

#include "gdds/script.h"
#include "../src/internal.h"

static int failures;

static void same(const char *what, long got, long want)
{
    if (got != want)
    {
        printf("FAIL %s: got %ld, want %ld\n", what, got, want);
        failures++;
    }
}

// --- What script.c needs from scene.c -------------------------------------

gd_node gd__nodes[GD_MAX_NODES];
int gd__node_count;

static const gd_transform identity = { FX_ONE, 0, 0, FX_ONE, 0, 0 };

gd_transform gd__global_transform(int node)
{
    gd_transform t = gd__nodes[node].local;
    for (int p = gd__nodes[node].parent; p != GD_NO_PARENT; p = gd__nodes[p].parent)
        t.o_x += gd__nodes[p].local.o_x, t.o_y += gd__nodes[p].local.o_y;
    return t;
}

int gd_node_parent(int node)
{
    return gd__valid(node) && gd__nodes[node].parent != GD_NO_PARENT ? gd__nodes[node].parent
                                                                     : -1;
}

const char *gd_node_name(int node)
{
    return gd__valid(node) ? gd__nodes[node].name : "";
}

gd_transform gd_node_get_transform(int node)
{
    return gd__valid(node) ? gd__nodes[node].local : identity;
}

void gd_node_set_position(int node, fx32 x, fx32 y)
{
    gd__nodes[node].local.o_x = x;
    gd__nodes[node].local.o_y = y;
}

bool gd_node_is_visible(int node)
{
    return gd__nodes[node].flags & GD_NODE_VISIBLE;
}

void gd_node_set_visible(int node, bool v)
{
    if (v)
        gd__nodes[node].flags |= GD_NODE_VISIBLE;
    else
        gd__nodes[node].flags &= ~GD_NODE_VISIBLE;
}

// --- Two script classes, as gd2nds would generate them --------------------

typedef struct {
    gd_object base;
    fx32 m_speed;
    gd_vector2 m_home;
    bool m_on;
    int32_t m_steps;
} gd_mover;

typedef struct {
    gd_mover base;
    int32_t m_extra;
} gd_runner;

static char log_buf[256];

static void mover_init(void *self)
{
    ((gd_mover *)self)->m_speed = FX(60);
    ((gd_mover *)self)->m_steps = 5;
}

static void runner_init(void *self)
{
    mover_init(self);
    ((gd_runner *)self)->m_extra = 9;
}

static void no_ready_vars(void *self)
{
    (void)self;
}

static void mover_ready(void *self)
{
    gd_object *o = self;
    strcat(log_buf, gd_node_name(o->node));
    strcat(log_buf, " ");
}

static void mover_process(void *self, fx32 delta)
{
    gd_mover *m = self;
    gd_node2d_translate(m->base.node, gd_v2(gd_fmul(m->m_speed, delta), 0));
}

static const gd_export mover_exports[] = {
    { "speed", offsetof(gd_mover, m_speed), GD_VALUE_FLOAT },
    { "home", offsetof(gd_mover, m_home), GD_VALUE_VECTOR2 },
    { "on", offsetof(gd_mover, m_on), GD_VALUE_BOOL },
    { "steps", offsetof(gd_mover, m_steps), GD_VALUE_INT },
};

static const gd_script_class mover_class = {
    .name = "res://mover.gd", .size = sizeof(gd_mover), .init_vars = mover_init,
    .ready_vars = no_ready_vars, .ready = mover_ready, .process = mover_process,
    .exports = mover_exports, .export_count = 4,
};

static const gd_script_class runner_class = {
    .name = "res://runner.gd", .base = &mover_class, .size = sizeof(gd_runner),
    .init_vars = runner_init, .ready_vars = no_ready_vars, .ready = mover_ready,
    .process = mover_process,
};

const gd_script_class *const gd_script_classes[] = { &mover_class, &runner_class };
const int gd_script_class_count = 2;

// --- A scene ----------------------------------------------------------------
//
// Main            (mover)
//   A             (runner, speed = 120, home = (1.5, -2), on, steps = 7)
//     A1          (mover)
//   B             (no script, unique name)
//     B1          (mover)

static struct {
    gd_scene_header h;
    gd_node_desc nodes[5];
    gd_export_value exports[4];
    char names[64];
} file;

static void build_scene(void)
{
    static const char *names[] = { "Main", "A", "A1", "B", "B1" };
    static const uint16_t parents[] = { GD_NO_PARENT, 0, 1, 0, 3 };
    static const uint16_t scripts[] = { 0, 1, 0, GD_NO_SCRIPT, 0 };
    const char *export_names[] = { "speed", "home", "on", "steps" };
    uint16_t offsets[9];
    size_t at = 0;
    for (int i = 0; i < 9; i++)
    {
        const char *n = i < 5 ? names[i] : export_names[i - 5];
        offsets[i] = (uint16_t)at;
        strcpy(file.names + at, n);
        at += strlen(n) + 1;
    }

    memcpy(file.h.magic, GD_SCENE_MAGIC, 4);
    file.h.node_count = 5;
    file.h.export_count = 4;
    file.h.nodes_off = offsetof(__typeof__(file), nodes);
    file.h.exports_off = offsetof(__typeof__(file), exports);
    file.h.names_off = offsetof(__typeof__(file), names);
    file.h.pixels_off = sizeof(file);
    file.h.total_size = sizeof(file);

    gd__node_count = 5;
    for (int i = 0; i < 5; i++)
    {
        file.nodes[i].parent = parents[i];
        file.nodes[i].script = scripts[i];
        file.nodes[i].name = offsets[i];
        gd__nodes[i].local = identity;
        gd__nodes[i].name = file.names + offsets[i];
        gd__nodes[i].parent = parents[i];
        gd__nodes[i].type = GD_TYPE_SPRITE2D;
        gd__nodes[i].flags = GD_NODE_VISIBLE | GD_NODE_CANVAS_ITEM;
    }
    gd__nodes[3].type = GD_TYPE_NODE2D;
    gd__nodes[3].flags |= GD_NODE_UNIQUE;

    gd_export_value values[] = {
        { 1, offsets[5], GD_VALUE_FLOAT, 0, 0, FX(120), 0 },
        { 1, offsets[6], GD_VALUE_VECTOR2, 0, 0, FX(1.5), FX(-2) },
        { 1, offsets[7], GD_VALUE_BOOL, 0, 0, 1, 0 },
        { 1, offsets[8], GD_VALUE_INT, 0, 0, 7, 0 },
    };
    memcpy(file.exports, values, sizeof(values));
}

int main(void)
{
    build_scene();
    const char *message = "";
    same("validate", gd__scripts_validate(&file.h, &message), 1);
    same("load", gd__scripts_load(&file.h), 1);
    gd__scripts_ready();

    // Children are ready before their parents, siblings in tree order.
    if (strcmp(log_buf, "A1 A B1 Main ") != 0)
    {
        printf("FAIL ready order: %s\n", log_buf);
        failures++;
    }

    gd_runner *a = gd_node_script(1, &runner_class);
    same("runner is a runner", a != NULL, 1);
    same("runner is a mover", gd_node_script(1, &mover_class) == (void *)a, 1);
    same("mover is not a runner", gd_node_is_script(0, &runner_class), 0);
    same("no script", gd_node_script(3, &mover_class) == NULL, 1);
    same("own init", a->m_extra, 9);
    same("export float", a->base.m_speed, FX(120));
    same("export vector x", a->base.m_home.x, FX(1.5));
    same("export vector y", a->base.m_home.y, FX(-2));
    same("export bool", a->base.m_on, 1);
    same("export int", a->base.m_steps, 7);
    same("default kept", ((gd_mover *)gd_node_script(0, &mover_class))->m_speed, FX(60));

    same("get_node child", gd_node_get_node(0, "A/A1"), 2);
    same("get_node parent", gd_node_get_node(2, "../../B/B1"), 4);
    same("get_node dot", gd_node_get_node(2, "."), 2);
    same("get_node unique", gd_node_get_node(4, "%B"), 3);
    same("get_node unique child", gd_node_get_node(1, "%B/B1"), 4);
    same("get_node missing", gd_node_get_node(0, "A/Nope"), -1);

    same("is node2d", gd_node_is_node2d(3), 1);
    same("is sprite2d", gd_node_is_sprite2d(3), 0);

    gd_node2d_set_position(1, gd_v2(FX(10), FX(20)));
    gd_node2d_set_position(2, gd_v2(FX(1), FX(2)));
    same("global position", gd_node2d_get_global_position(2).y, FX(22));
    gd_canvas_item_hide(1);
    same("hidden in tree", gd_canvas_item_is_visible_in_tree(2), 0);
    gd_canvas_item_show(1);
    same("shown in tree", gd_canvas_item_is_visible_in_tree(2), 1);

    // Sixty frames of 120 px/s move A by 120 pixels exactly.
    for (int i = 0; i < 60; i++)
        gd_scene_process();
    same("process", gd_node2d_get_position(1).x, FX(130));

    gd_print_str("floats ");
    gd_print_float(FX(2));
    gd_print_str(" ");
    gd_print_float(FX(0.1));
    gd_print_str(" ");
    gd_print_float(FX(-93.25));
    gd_print_str(" ");
    gd_print_float(1);
    gd_print_str(" ");
    gd_print_float(FX(1) - 1);
    gd_print_end();
    gd_print_vector2(gd_v2(FX(64), FX(-96.5)));
    gd_print_str(" ");
    gd_print_int(-42);
    gd_print_str(" ");
    gd_print_bool(true);
    gd_print_str(" ");
    gd_print_node(1);
    gd_print_end();

    gd__scripts_unload();
    same("unloaded", gd_node_script(1, &runner_class) == NULL, 1);

    if (failures == 0)
        printf("script: all passed\n");
    return failures != 0;
}
