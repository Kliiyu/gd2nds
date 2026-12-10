/* A host-side stand-in for the DS runtime's script API, declaring just
 * what generated script code calls, so tests can compile that code with
 * the host's C compiler. The real definitions are in runtime/include. */

#ifndef GDDS_SCRIPT_STUB_H
#define GDDS_SCRIPT_STUB_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef int32_t fx32;
#define FX_SHIFT 12
#define FX_ONE (1 << FX_SHIFT)
#define GD_I2F(i) ((fx32)((i) * FX_ONE))
#define GD_F2I(f) ((int32_t)((f) / FX_ONE))

typedef struct { fx32 x, y; } gd_vector2;

enum { GD_VALUE_BOOL, GD_VALUE_INT, GD_VALUE_FLOAT, GD_VALUE_VECTOR2 };

typedef struct { const char *name; uint16_t offset; uint8_t type; } gd_export;

typedef struct gd_script_class gd_script_class;
struct gd_script_class {
    const char *name;
    const gd_script_class *base;
    uint16_t size;
    void (*init_vars)(void *self);
    void (*ready_vars)(void *self);
    void (*ready)(void *self);
    void (*process)(void *self, fx32 delta);
    void (*physics_process)(void *self, fx32 delta);
    const gd_export *exports;
    uint16_t export_count;
    const void *vtable;
};

typedef struct { const gd_script_class *cls; int node; } gd_object;

void *gd_node_script(int node, const gd_script_class *cls);
bool gd_node_is_script(int node, const gd_script_class *cls);
int gd_node_get_node(int from, const char *path);
int gd_node_get_parent(int node);
bool gd_node_is_node(int node);
bool gd_node_is_canvas_item(int node);
bool gd_node_is_node2d(int node);
bool gd_node_is_sprite2d(int node);
bool gd_node_is_animated_sprite2d(int node);

gd_vector2 gd_node2d_get_position(int node);
void gd_node2d_set_position(int node, gd_vector2 v);
gd_vector2 gd_node2d_get_global_position(int node);
void gd_node2d_translate(int node, gd_vector2 v);
bool gd_canvas_item_is_visible(int node);
void gd_canvas_item_set_visible(int node, bool v);
void gd_canvas_item_show(int node);
void gd_canvas_item_hide(int node);
bool gd_canvas_item_is_visible_in_tree(int node);

fx32 gd_fmul(fx32 a, fx32 b);
fx32 gd_fdiv(fx32 a, fx32 b);
fx32 gd_fmod(fx32 a, fx32 b);
int32_t gd_idiv(int32_t a, int32_t b);
int32_t gd_imod(int32_t a, int32_t b);
int32_t gd_ipow(int32_t a, int32_t b);

gd_vector2 gd_v2_add(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_sub(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_mul(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_div(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_mulf(gd_vector2 a, fx32 b);
gd_vector2 gd_v2_divf(gd_vector2 a, fx32 b);
gd_vector2 gd_v2_neg(gd_vector2 a);
bool gd_v2_eq(gd_vector2 a, gd_vector2 b);
bool gd_v2_is_zero(gd_vector2 a);
gd_vector2 gd_v2_clamp(gd_vector2 v, gd_vector2 lo, gd_vector2 hi);
fx32 gd_v2_length(gd_vector2 v);
gd_vector2 gd_v2_normalized(gd_vector2 v);

fx32 gd_sin(fx32 x);
fx32 gd_cos(fx32 x);
fx32 gd_absf(fx32 x);
int32_t gd_absi(int32_t x);
fx32 gd_clampf(fx32 v, fx32 lo, fx32 hi);
int32_t gd_clampi(int32_t v, int32_t lo, int32_t hi);

bool gd_input_is_action_pressed(uint32_t mask, bool exact);
bool gd_input_is_action_just_pressed(uint32_t mask, bool exact);
bool gd_input_is_action_just_released(uint32_t mask, bool exact);
fx32 gd_input_get_action_strength(uint32_t mask, bool exact);
fx32 gd_input_get_axis(uint32_t neg, uint32_t pos);
gd_vector2 gd_input_get_vector(uint32_t nx, uint32_t px, uint32_t ny, uint32_t py, fx32 deadzone);

void gd_print_bool(bool v);
void gd_print_int(int32_t v);
void gd_print_float(fx32 v);
void gd_print_vector2(gd_vector2 v);
void gd_print_str(const char *s);
void gd_print_node(int node);
void gd_print_end(void);

#endif
