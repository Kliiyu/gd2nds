// SPDX-License-Identifier: MIT
//
// Godot's Input singleton on DS buttons. Actions are masks of buttons
// (see gd2nds_input.h); an action is pressed while any of its buttons is.

#include "gdds/script.h"
#include "internal.h"

static uint32_t held, held_before;

void gd__input_update(uint32_t keys_held)
{
    held_before = held;
    held = keys_held;
}

// With `exact`, Godot only counts the action if nothing else is held
// along with it.
static bool pressed(uint32_t keys, uint32_t mask, bool exact)
{
    if ((keys & mask) == 0)
        return false;
    return !exact || (keys & ~mask) == 0;
}

bool gd_input_is_action_pressed(uint32_t mask, bool exact)
{
    return pressed(held, mask, exact);
}

bool gd_input_is_action_just_pressed(uint32_t mask, bool exact)
{
    return pressed(held, mask, exact) && !pressed(held_before, mask, exact);
}

bool gd_input_is_action_just_released(uint32_t mask, bool exact)
{
    return !pressed(held, mask, exact) && pressed(held_before, mask, exact);
}

fx32 gd_input_get_action_strength(uint32_t mask, bool exact)
{
    return pressed(held, mask, exact) ? FX_ONE : 0;
}

fx32 gd_input_get_axis(uint32_t negative, uint32_t positive)
{
    return gd_input_get_action_strength(positive, false) -
           gd_input_get_action_strength(negative, false);
}

// As Godot: inside the deadzone is zero, beyond length 1 is normalized,
// and in between is rescaled so the deadzone's edge is 0. A negative
// deadzone means the actions' own, which gd2nds takes as Godot's
// default of 0.5. On buttons the length is 0, 1 or the square root of 2.
gd_vector2 gd_input_get_vector(uint32_t negative_x, uint32_t positive_x,
                               uint32_t negative_y, uint32_t positive_y, fx32 deadzone)
{
    gd_vector2 v = gd_v2(gd_input_get_axis(negative_x, positive_x),
                         gd_input_get_axis(negative_y, positive_y));
    if (deadzone < 0)
        deadzone = FX_ONE / 2;
    fx32 length = gd_v2_length(v);
    if (length <= deadzone)
        return gd_v2(0, 0);
    if (length > FX_ONE)
        return gd_v2_normalized(v);
    // v * inverse_lerp(deadzone, 1, length) / length
    fx32 scale = gd_fdiv(gd_fdiv(length - deadzone, FX_ONE - deadzone), length);
    return gd_v2_mulf(v, scale);
}
