// SPDX-License-Identifier: MIT
//
// Host test for runtime/src/input.c. crates/gd2nds/tests/runtime.rs
// builds and runs it.

#include <stdio.h>

#include "gdds/script.h"
#include "../src/internal.h"

enum { A = 1, B = 2, RIGHT = 16, LEFT = 32, UP = 64, DOWN = 128, R = 256 };

static int failures;

static void same(const char *what, long got, long want)
{
    if (got != want)
    {
        printf("FAIL %s: got %ld, want %ld\n", what, got, want);
        failures++;
    }
}

int main(void)
{
    gd__input_update(A);
    same("pressed", gd_input_is_action_pressed(A | B, false), 1);
    same("just pressed", gd_input_is_action_just_pressed(A | B, false), 1);
    same("not pressed", gd_input_is_action_pressed(R, false), 0);
    same("no buttons", gd_input_is_action_pressed(0, false), 0);

    // B joins A: the action stays pressed, so it is not just pressed again.
    gd__input_update(A | B);
    same("still pressed", gd_input_is_action_just_pressed(A | B, false), 0);
    same("exact", gd_input_is_action_pressed(A, true), 0);
    same("exact both", gd_input_is_action_pressed(A | B, true), 1);

    gd__input_update(0);
    same("just released", gd_input_is_action_just_released(A | B, false), 1);
    same("released", gd_input_is_action_pressed(A, false), 0);

    gd__input_update(RIGHT | UP);
    same("strength", gd_input_get_action_strength(RIGHT, false), FX_ONE);
    same("axis", gd_input_get_axis(LEFT, RIGHT), FX_ONE);
    same("axis both", gd_input_get_axis(UP, UP), 0);

    gd_vector2 v = gd_input_get_vector(LEFT, RIGHT, UP, DOWN, -FX_ONE);
    same("diagonal x", v.x, 2896);
    same("diagonal y", v.y, -2896);

    gd__input_update(LEFT);
    v = gd_input_get_vector(LEFT, RIGHT, UP, DOWN, -FX_ONE);
    same("left x", v.x, -FX_ONE);
    same("left y", v.y, 0);
    v = gd_input_get_vector(LEFT, RIGHT, UP, DOWN, FX_ONE);
    same("inside deadzone", v.x, 0);

    if (failures == 0)
        printf("input: all passed\n");
    return failures != 0;
}
