// SPDX-License-Identifier: MIT
//
// What compiled GDScript calls in the runtime.
//
// gd2nds compiles each script to a C struct and a gd_script_class that
// describes it. When a scene loads, the runtime gives every node with a
// script an instance of its class: a block of memory that starts with a
// gd_object, then the base class's variables, then the class's own. Nodes
// are numbers (their index in the scene, in tree order); -1 is null.

#ifndef GDDS_SCRIPT_H
#define GDDS_SCRIPT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "gdds/gdds.h"
#include "gdds/math.h"

// The types an exported variable can have; scene files use them too.
enum {
    GD_VALUE_BOOL = 0,
    GD_VALUE_INT = 1,
    GD_VALUE_FLOAT = 2,
    GD_VALUE_VECTOR2 = 3,
};

// An exported variable: where it lives in the instance.
typedef struct {
    const char *name;
    uint16_t offset;
    uint8_t type;               // GD_VALUE_*
} gd_export;

typedef struct gd_script_class gd_script_class;
struct gd_script_class {
    const char *name;           // the script's res:// path
    const gd_script_class *base; // the script it extends, or NULL
    uint16_t size;              // of an instance
    // Set the variables' initial values, base class first.
    void (*init_vars)(void *self);
    // Set the @onready variables, base class first.
    void (*ready_vars)(void *self);
    // Engine callbacks, inherited from the base script; NULL if none.
    void (*ready)(void *self);
    void (*process)(void *self, fx32 delta);
    void (*physics_process)(void *self, fx32 delta);
    // The class's own exported variables; the base class has its own.
    const gd_export *exports;
    uint16_t export_count;
    // Method pointers for calls that a subclass can override.
    const void *vtable;
};

// Every instance starts with this.
typedef struct {
    const gd_script_class *cls;
    int node;
} gd_object;

// The project's script classes, which scene files name by index. gd2nds
// generates them.
extern const gd_script_class *const gd_script_classes[];
extern const int gd_script_class_count;

// Call _physics_process and then _process on every node with a script, in
// tree order. Call once a frame, before gd_scene_update().
void gd_scene_process(void);

// The node's script instance if its script is `cls` or extends it, or NULL.
void *gd_node_script(int node, const gd_script_class *cls);
bool gd_node_is_script(int node, const gd_script_class *cls);

// get_node(): names separated by "/", ".." and ".", or "%Name" for a node
// with a unique name. Prints an error and gives -1 if there is none.
int gd_node_get_node(int from, const char *path);
int gd_node_get_parent(int node);

// `is` tests for engine classes.
bool gd_node_is_node(int node);
bool gd_node_is_canvas_item(int node);
bool gd_node_is_node2d(int node);
bool gd_node_is_sprite2d(int node);
bool gd_node_is_animated_sprite2d(int node);
bool gd_node_is_tile_map_layer(int node);
bool gd_node_is_camera2d(int node);

// Node2D and CanvasItem properties and methods.
gd_vector2 gd_node2d_get_position(int node);
void gd_node2d_set_position(int node, gd_vector2 v);
gd_vector2 gd_node2d_get_global_position(int node);
void gd_node2d_translate(int node, gd_vector2 v);
bool gd_canvas_item_is_visible(int node);
void gd_canvas_item_set_visible(int node, bool v);
void gd_canvas_item_show(int node);
void gd_canvas_item_hide(int node);
bool gd_canvas_item_is_visible_in_tree(int node);
int32_t gd_canvas_item_get_z_index(int node);
void gd_canvas_item_set_z_index(int node, int32_t v);
bool gd_canvas_item_is_z_relative(int node);
void gd_canvas_item_set_z_relative(int node, bool v);

// Camera2D properties and methods. Changes show at the end of the frame.
void gd_camera2d_make_current(int node);
bool gd_camera2d_is_current(int node);
void gd_camera2d_reset_smoothing(int node);
void gd_camera2d_force_update_scroll(int node);
gd_vector2 gd_camera2d_get_screen_center_position(int node);
gd_vector2 gd_camera2d_get_target_position(int node);
bool gd_camera2d_is_enabled(int node);
void gd_camera2d_set_enabled(int node, bool v);
gd_vector2 gd_camera2d_get_offset(int node);
void gd_camera2d_set_offset(int node, gd_vector2 v);
bool gd_camera2d_get_limit_enabled(int node);
void gd_camera2d_set_limit_enabled(int node, bool v);
bool gd_camera2d_get_limit_smoothed(int node);
void gd_camera2d_set_limit_smoothed(int node, bool v);
bool gd_camera2d_get_position_smoothing_enabled(int node);
void gd_camera2d_set_position_smoothing_enabled(int node, bool v);
bool gd_camera2d_get_drag_horizontal_enabled(int node);
void gd_camera2d_set_drag_horizontal_enabled(int node, bool v);
bool gd_camera2d_get_drag_vertical_enabled(int node);
void gd_camera2d_set_drag_vertical_enabled(int node, bool v);
int32_t gd_camera2d_get_limit_left(int node);
void gd_camera2d_set_limit_left(int node, int32_t v);
int32_t gd_camera2d_get_limit_top(int node);
void gd_camera2d_set_limit_top(int node, int32_t v);
int32_t gd_camera2d_get_limit_right(int node);
void gd_camera2d_set_limit_right(int node, int32_t v);
int32_t gd_camera2d_get_limit_bottom(int node);
void gd_camera2d_set_limit_bottom(int node, int32_t v);
fx32 gd_camera2d_get_position_smoothing_speed(int node);
void gd_camera2d_set_position_smoothing_speed(int node, fx32 v);
fx32 gd_camera2d_get_drag_left_margin(int node);
void gd_camera2d_set_drag_left_margin(int node, fx32 v);
fx32 gd_camera2d_get_drag_top_margin(int node);
void gd_camera2d_set_drag_top_margin(int node, fx32 v);
fx32 gd_camera2d_get_drag_right_margin(int node);
void gd_camera2d_set_drag_right_margin(int node, fx32 v);
fx32 gd_camera2d_get_drag_bottom_margin(int node);
void gd_camera2d_set_drag_bottom_margin(int node, fx32 v);
fx32 gd_camera2d_get_drag_horizontal_offset(int node);
void gd_camera2d_set_drag_horizontal_offset(int node, fx32 v);
fx32 gd_camera2d_get_drag_vertical_offset(int node);
void gd_camera2d_set_drag_vertical_offset(int node, fx32 v);

// Input. Actions are bit masks of DS keys, from gd2nds_input.h. `exact`
// is Godot's exact_match: no other key may be held.
bool gd_input_is_action_pressed(uint32_t mask, bool exact);
bool gd_input_is_action_just_pressed(uint32_t mask, bool exact);
bool gd_input_is_action_just_released(uint32_t mask, bool exact);
fx32 gd_input_get_action_strength(uint32_t mask, bool exact);
fx32 gd_input_get_axis(uint32_t negative, uint32_t positive);
gd_vector2 gd_input_get_vector(uint32_t negative_x, uint32_t positive_x,
                               uint32_t negative_y, uint32_t positive_y, fx32 deadzone);

// print(): each argument in turn, then gd_print_end() for the newline.
// Output goes to the bottom screen's console, formatted as Godot does.
void gd_print_bool(bool v);
void gd_print_int(int32_t v);
void gd_print_float(fx32 v);
void gd_print_vector2(gd_vector2 v);
void gd_print_str(const char *s);
void gd_print_node(int node);
void gd_print_end(void);

#endif // GDDS_SCRIPT_H
