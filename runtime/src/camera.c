// SPDX-License-Identifier: MIT
//
// Camera2D, following scene/2d/camera_2d.cpp in Godot 4.7: drag margins,
// limits, position smoothing and offset. Zoom and rotation are left out,
// since DS tile backgrounds can't scale; gd2nds warns about them. Nothing
// here touches DS hardware, so the host can build it for tests.

#include <stdio.h>
#include <string.h>

#include "gdds/script.h"
#include "internal.h"

enum { LEFT, TOP, RIGHT, BOTTOM };

typedef struct {
    gd_camera_desc d;           // the properties, which scripts can change
    // Godot's drag_*_offset_changed: use the new offset once even if the
    // camera only moves at its drag margins.
    bool offset_x_changed, offset_y_changed;
    gd_vector2 pos;             // where the camera wants to be
    gd_vector2 smoothed;        // where smoothing has got to
    gd_vector2 origin;          // the screen's top-left in the world
} gd_camera;

static gd_camera cameras[GD_MAX_CAMERAS];
static int camera_count;
static int current;             // -1 for none

static const gd_vector2 half_screen = { FX(GDDS_SCREEN_WIDTH / 2), FX(GDDS_SCREEN_HEIGHT / 2) };

// Half the screen, if the camera's node is at its centre.
static gd_vector2 anchor(const gd_camera *c)
{
    return (c->d.flags & GD_CAMERA_FIXED_TOP_LEFT) ? gd_v2(0, 0) : half_screen;
}

// Keep the screen, which starts at `start` and is `size` long, between two
// limits in whole pixels. If it does not fit, centre it on them.
static fx32 limit_axis(fx32 start, fx32 size, int32_t low, int32_t high)
{
    int64_t lo = (int64_t)low << FX_SHIFT, hi = (int64_t)high << FX_SHIFT;
    if (lo > hi - size)
        return (fx32)((lo + hi - size) / 2);
    if (start < lo)
        return (fx32)lo;
    if (start > hi - size)
        return (fx32)(hi - size);
    return start;
}

static gd_vector2 limited(const gd_camera *c, gd_vector2 top_left)
{
    return gd_v2(limit_axis(top_left.x, 2 * half_screen.x, c->d.limit[LEFT], c->d.limit[RIGHT]),
                 limit_axis(top_left.y, 2 * half_screen.y, c->d.limit[TOP], c->d.limit[BOTTOM]));
}

// One axis of ANCHOR_MODE_DRAG_CENTER. `before` and `after` are the drag
// margins on the axis's left or top, and right or bottom.
static fx32 drag_axis(fx32 pos, fx32 target, fx32 half, bool drag, fx32 before, fx32 after,
                      fx32 offset)
{
    if (drag)
    {
        pos = gd_minf(pos, target + gd_fmul(half, before));
        return gd_maxf(pos, target - gd_fmul(half, after));
    }
    return target + gd_fmul(gd_fmul(half, offset < 0 ? after : before), offset);
}

static void place(gd_camera *c, gd_vector2 center)
{
    gd_vector2 top_left = gd_v2_sub(center, anchor(c));
    uint16_t smooth = GD_CAMERA_SMOOTHING | GD_CAMERA_LIMIT_SMOOTHED;
    if ((c->d.flags & GD_CAMERA_LIMIT_ENABLED) && (c->d.flags & smooth) != smooth)
        top_left = limited(c, top_left);
    c->origin = gd_v2_add(top_left, gd_v2(c->d.offset_x, c->d.offset_y));
}

static gd_vector2 node_position(const gd_camera *c)
{
    gd_transform t = gd__global_transform(c->d.node);
    return gd_v2(t.o_x, t.o_y);
}

// Godot's Camera2D::_update_scroll(). `delta` is how far smoothing moves on.
static void update_scroll(gd_camera *c, fx32 delta)
{
    gd_vector2 target = node_position(c);
    const gd_camera_desc *d = &c->d;

    if (d->flags & GD_CAMERA_FIXED_TOP_LEFT)
        c->pos = target;
    else
    {
        c->pos.x = drag_axis(c->pos.x, target.x, half_screen.x,
                             (d->flags & GD_CAMERA_DRAG_HORIZONTAL) && !c->offset_x_changed,
                             d->drag_margin[LEFT], d->drag_margin[RIGHT], d->drag_offset_x);
        c->pos.y = drag_axis(c->pos.y, target.y, half_screen.y,
                             (d->flags & GD_CAMERA_DRAG_VERTICAL) && !c->offset_y_changed,
                             d->drag_margin[TOP], d->drag_margin[BOTTOM], d->drag_offset_y);
        c->offset_x_changed = c->offset_y_changed = false;
    }

    if ((d->flags & GD_CAMERA_LIMIT_ENABLED) && (d->flags & GD_CAMERA_LIMIT_SMOOTHED))
        c->pos = gd_v2_add(limited(c, gd_v2_sub(c->pos, anchor(c))), anchor(c));

    if (d->flags & GD_CAMERA_SMOOTHING)
    {
        fx32 weight = gd_fmul(d->smoothing_speed, delta);
        c->smoothed = gd_v2_add(c->smoothed, gd_v2_mulf(gd_v2_sub(c->pos, c->smoothed), weight));
    }
    else
        c->smoothed = c->pos;
    place(c, c->smoothed);
}

// The first enabled camera in tree order, or -1.
static int first_enabled(void)
{
    for (int i = 0; i < camera_count; i++)
    {
        if (cameras[i].d.flags & GD_CAMERA_ENABLED)
            return i;
    }
    return -1;
}

void gd__cameras_load(const gd_scene_header *h)
{
    const uint8_t *base = (const uint8_t *)h;
    const gd_camera_desc *descs = (const gd_camera_desc *)(base + h->cameras_off);
    memset(cameras, 0, sizeof(cameras));
    camera_count = h->camera_count;
    for (int i = 0; i < camera_count; i++)
    {
        gd_camera *c = &cameras[i];
        c->d = descs[i];
        // A camera starts on its node, without smoothing or drag margins.
        c->pos = c->smoothed = node_position(c);
        place(c, c->pos);
    }
    current = first_enabled();
}

void gd__camera_update(void)
{
    if (current >= 0 && current < camera_count)
        update_scroll(&cameras[current], gd__delta);
}

gd_vector2 gd__camera_origin(void)
{
    // Without a camera, the world's origin is the screen's corner.
    if (current < 0 || current >= camera_count)
        return gd_v2(0, 0);
    return cameras[current].origin;
}

// ---------------------------------------------------------------------------
// What scripts can do with a Camera2D

static int find_camera(int node)
{
    for (int i = 0; i < camera_count; i++)
    {
        if (cameras[i].d.node == node)
            return i;
    }
    printf("error: \"%s\" is not a camera\n", gd_node_name(node));
    return -1;
}

static bool get_flag(int node, uint16_t flag)
{
    int i = find_camera(node);
    return i >= 0 && (cameras[i].d.flags & flag);
}

static void set_flag(int node, uint16_t flag, bool on)
{
    int i = find_camera(node);
    if (i < 0)
        return;
    if (on)
        cameras[i].d.flags |= flag;
    else
        cameras[i].d.flags &= ~flag;
}

void gd_camera2d_make_current(int node)
{
    int i = find_camera(node);
    if (i < 0)
        return;
    if (!(cameras[i].d.flags & GD_CAMERA_ENABLED))
    {
        printf("error: camera \"%s\" is not enabled\n", gd_node_name(node));
        return;
    }
    current = i;
}

bool gd_camera2d_is_current(int node)
{
    int i = find_camera(node);
    return i >= 0 && i == current;
}

void gd_camera2d_reset_smoothing(int node)
{
    int i = find_camera(node);
    if (i < 0)
        return;
    if (i == current)
        update_scroll(&cameras[i], gd__delta);
    cameras[i].smoothed = cameras[i].pos;
}

void gd_camera2d_force_update_scroll(int node)
{
    int i = find_camera(node);
    if (i >= 0 && i == current)
        update_scroll(&cameras[i], gd__delta);
}

gd_vector2 gd_camera2d_get_screen_center_position(int node)
{
    int i = find_camera(node);
    return i < 0 ? gd_v2(0, 0) : gd_v2_add(cameras[i].origin, half_screen);
}

gd_vector2 gd_camera2d_get_target_position(int node)
{
    int i = find_camera(node);
    return i < 0 ? gd_v2(0, 0) : cameras[i].pos;
}

bool gd_camera2d_is_enabled(int node)
{
    return get_flag(node, GD_CAMERA_ENABLED);
}

void gd_camera2d_set_enabled(int node, bool v)
{
    set_flag(node, GD_CAMERA_ENABLED, v);
    int i = find_camera(node);
    // Turning the current camera off hands over to the next enabled one,
    // and turning one on makes it current if there is none.
    if (i >= 0 && (v ? current < 0 : i == current))
        current = first_enabled();
}

gd_vector2 gd_camera2d_get_offset(int node)
{
    int i = find_camera(node);
    return i < 0 ? gd_v2(0, 0) : gd_v2(cameras[i].d.offset_x, cameras[i].d.offset_y);
}

void gd_camera2d_set_offset(int node, gd_vector2 v)
{
    int i = find_camera(node);
    if (i < 0)
        return;
    cameras[i].d.offset_x = v.x;
    cameras[i].d.offset_y = v.y;
}

#define FLAG_PROPERTY(name, flag)                                                              \
    bool gd_camera2d_get_##name(int node) { return get_flag(node, flag); }                     \
    void gd_camera2d_set_##name(int node, bool v) { set_flag(node, flag, v); }

FLAG_PROPERTY(limit_enabled, GD_CAMERA_LIMIT_ENABLED)
FLAG_PROPERTY(limit_smoothed, GD_CAMERA_LIMIT_SMOOTHED)
FLAG_PROPERTY(position_smoothing_enabled, GD_CAMERA_SMOOTHING)
FLAG_PROPERTY(drag_horizontal_enabled, GD_CAMERA_DRAG_HORIZONTAL)
FLAG_PROPERTY(drag_vertical_enabled, GD_CAMERA_DRAG_VERTICAL)

#define VALUE_PROPERTY(name, field)                                                            \
    int32_t gd_camera2d_get_##name(int node)                                                   \
    {                                                                                          \
        int i = find_camera(node);                                                             \
        return i < 0 ? 0 : cameras[i].d.field;                                                 \
    }                                                                                          \
    void gd_camera2d_set_##name(int node, int32_t v)                                           \
    {                                                                                          \
        int i = find_camera(node);                                                             \
        if (i >= 0)                                                                            \
            cameras[i].d.field = v;                                                            \
    }

VALUE_PROPERTY(limit_left, limit[LEFT])
VALUE_PROPERTY(limit_top, limit[TOP])
VALUE_PROPERTY(limit_right, limit[RIGHT])
VALUE_PROPERTY(limit_bottom, limit[BOTTOM])
VALUE_PROPERTY(position_smoothing_speed, smoothing_speed)
VALUE_PROPERTY(drag_left_margin, drag_margin[LEFT])
VALUE_PROPERTY(drag_top_margin, drag_margin[TOP])
VALUE_PROPERTY(drag_right_margin, drag_margin[RIGHT])
VALUE_PROPERTY(drag_bottom_margin, drag_margin[BOTTOM])

fx32 gd_camera2d_get_drag_horizontal_offset(int node)
{
    int i = find_camera(node);
    return i < 0 ? 0 : cameras[i].d.drag_offset_x;
}

void gd_camera2d_set_drag_horizontal_offset(int node, fx32 v)
{
    int i = find_camera(node);
    if (i < 0 || cameras[i].d.drag_offset_x == v)
        return;
    cameras[i].d.drag_offset_x = v;
    cameras[i].offset_x_changed = true;
}

fx32 gd_camera2d_get_drag_vertical_offset(int node)
{
    int i = find_camera(node);
    return i < 0 ? 0 : cameras[i].d.drag_offset_y;
}

void gd_camera2d_set_drag_vertical_offset(int node, fx32 v)
{
    int i = find_camera(node);
    if (i < 0 || cameras[i].d.drag_offset_y == v)
        return;
    cameras[i].d.drag_offset_y = v;
    cameras[i].offset_y_changed = true;
}
