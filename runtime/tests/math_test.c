// SPDX-License-Identifier: MIT
//
// Host test for runtime/src/math.c: checks the fixed-point functions
// against double-precision answers. crates/gd2nds/tests/runtime.rs builds
// and runs it with the host's C compiler.

#include <math.h>
#include <stdio.h>

#include "gdds/math.h"

static int failures;

#define F(x) ((fx32)lround((x) * 4096.0))

static void near(const char *what, fx32 got, double want, double tolerance)
{
    double g = got / 4096.0;
    if (fabs(g - want) > tolerance)
    {
        printf("FAIL %s: got %f (raw %d), want %f\n", what, g, got, want);
        failures++;
    }
}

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
    const double step = 1.0 / 4096.0;

    // Conversions truncate toward zero, as int(x) does in Godot.
    same("I2F", GD_I2F(-3), -3 * 4096);
    same("F2I 2.75", GD_F2I(F(2.75)), 2);
    same("F2I -2.75", GD_F2I(F(-2.75)), -2);

    near("fmul", gd_fmul(F(1.5), F(-2.25)), -3.375, step);
    near("fdiv", gd_fdiv(F(7), F(2)), 3.5, step);
    near("fdiv small", gd_fdiv(F(1), F(3)), 1.0 / 3.0, step);
    same("fdiv by zero", gd_fdiv(F(1), 0), INT32_MAX);
    same("fdiv -1 by zero", gd_fdiv(F(-1), 0), INT32_MIN);
    near("fmod", gd_fmod(F(-7.5), F(2)), fmod(-7.5, 2), step);
    same("idiv", gd_idiv(-7, 2), -3);
    same("idiv by zero", gd_idiv(7, 0), 0);
    same("idiv min", gd_idiv(INT32_MIN, -1), INT32_MIN);
    same("imod", gd_imod(-7, 2), -1);
    same("ipow", gd_ipow(3, 4), 81);
    same("ipow wraps", gd_ipow(2, 31), INT32_MIN);
    same("ipow negative", gd_ipow(2, -1), 0);

    same("floori", gd_floori(F(-1.5)), -2);
    same("ceili", gd_ceili(F(-1.5)), -1);
    same("ceili 1.25", gd_ceili(F(1.25)), 2);
    same("roundi 2.5", gd_roundi(F(2.5)), 3);
    same("roundi -2.5", gd_roundi(F(-2.5)), -3);
    same("roundi -2.4", gd_roundi(F(-2.4)), -2);
    near("floorf", gd_floorf(F(-0.25)), -1, 0);
    near("ceilf", gd_ceilf(F(0.25)), 1, 0);
    near("roundf", gd_roundf(F(-0.5)), -1, 0);
    same("posmod", gd_posmod(-7, 3), 2);
    same("posmod negative", gd_posmod(7, -3), -2);
    near("fposmod", gd_fposmod(F(-1.5), F(1)), 0.5, 0);
    near("wrapf", gd_wrapf(F(370), F(0), F(360)), 10, 0);
    near("wrapf below", gd_wrapf(F(-10), F(0), F(360)), 350, 0);
    same("wrapi", gd_wrapi(-1, 0, 4), 3);
    near("lerpf", gd_lerpf(F(10), F(20), F(0.25)), 12.5, step);
    near("move_toward", gd_move_toward(F(1), F(5), F(1.5)), 2.5, 0);
    near("move_toward arrives", gd_move_toward(F(1), F(2), F(1.5)), 2, 0);
    near("move_toward down", gd_move_toward(F(1), F(-5), F(1.5)), -0.5, 0);
    near("clampf", gd_clampf(F(5), F(0), F(3)), 3, 0);
    near("signf", gd_signf(F(-0.1)), -1, 0);
    same("absi", gd_absi(-4), 4);

    same("is_zero_approx", gd_is_zero_approx(1), 1);
    same("is_zero_approx no", gd_is_zero_approx(F(0.01)), 0);
    same("is_equal_approx", gd_is_equal_approx(F(1000), F(1000) + 40), 1);
    same("is_equal_approx no", gd_is_equal_approx(F(1), F(1.01)), 0);

    near("sqrt", gd_sqrt(F(2)), sqrt(2.0), step);
    near("sqrt big", gd_sqrt(F(40000)), 200, step);
    near("sqrt small", gd_sqrt(F(0.25)), 0.5, step);
    same("sqrt negative", gd_sqrt(F(-4)), 0);
    near("deg_to_rad", gd_deg_to_rad(F(180)), M_PI, step);
    near("rad_to_deg", gd_rad_to_deg(F(M_PI / 2)), 90, 0.02);

    for (double a = -7; a <= 7; a += 0.37)
    {
        near("sin", gd_sin(F(a)), sin(a), 0.002);
        near("cos", gd_cos(F(a)), cos(a), 0.002);
    }

    gd_math_seed(1234);
    for (int i = 0; i < 1000; i++)
    {
        int32_t r = gd_randi_range(-3, 3);
        if (r < -3 || r > 3)
            same("randi_range", r, 0);
        fx32 f = gd_randf();
        if (f < 0 || f >= FX_ONE)
            same("randf", f, 0);
        if (gd_randi() < 0)
            same("randi", -1, 0);
        fx32 g = gd_randf_range(F(2), F(4));
        if (g < F(2) || g > F(4))
            same("randf_range", g, 0);
    }

    // Vector2
    gd_vector2 v = gd_v2(F(3), F(-4));
    near("length", gd_v2_length(v), 5, step);
    near("length_squared", gd_v2_length_squared(v), 25, 0);
    gd_vector2 n = gd_v2_normalized(v);
    near("normalized x", n.x, 0.6, step);
    near("normalized y", n.y, -0.8, step);
    n = gd_v2_normalized(gd_v2(F(0.001), 0));
    near("normalized tiny", n.x, 1, step);
    n = gd_v2_normalized(gd_v2(0, 0));
    same("normalized zero", n.x | n.y, 0);
    near("big length", gd_v2_length(gd_v2(F(30000), F(40000))), 50000, step);
    near("distance_to", gd_v2_distance_to(gd_v2(F(1), F(1)), gd_v2(F(4), F(5))), 5, step);
    near("distance_squared_to", gd_v2_distance_squared_to(gd_v2(F(1), F(1)), gd_v2(F(4), F(5))), 25, 0);
    near("dot", gd_v2_dot(v, gd_v2(F(2), F(0.5))), 4, 0);
    near("cross", gd_v2_cross(v, gd_v2(F(2), F(0.5))), 9.5, 0);
    gd_vector2 c = gd_v2_clamp(gd_v2(F(300), F(-5)), gd_v2(F(8), F(8)), gd_v2(F(248), F(184)));
    near("clamp x", c.x, 248, 0);
    near("clamp y", c.y, 8, 0);
    gd_vector2 l = gd_v2_limit_length(v, F(1));
    near("limit_length", gd_v2_length(l), 1, 2 * step);
    gd_vector2 m = gd_v2_move_toward(gd_v2(0, 0), v, F(2.5));
    near("move_toward x", m.x, 1.5, step);
    near("move_toward y", m.y, -2, step);
    gd_vector2 r = gd_v2_rotated(gd_v2(F(1), 0), F(M_PI / 2));
    near("rotated x", r.x, 0, 0.002);
    near("rotated y", r.y, 1, 0.002);
    gd_vector2 o = gd_v2_orthogonal(v);
    near("orthogonal x", o.x, -4, 0);
    near("orthogonal y", o.y, -3, 0);
    gd_vector2 d = gd_v2_direction_to(gd_v2(F(1), F(1)), gd_v2(F(1), F(5)));
    near("direction_to", d.y, 1, step);
    gd_vector2 s = gd_v2_mulf(gd_v2(F(1), F(-0.5)), F(70.0 / 60.0));
    near("mulf", s.y, -35.0 / 60.0, 2 * step);

    if (failures == 0)
        printf("math: all passed\n");
    return failures != 0;
}
