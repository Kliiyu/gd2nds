// SPDX-License-Identifier: MIT
//
// Fixed-point math for compiled GDScript.
//
// GDScript's float is a 20.12 fixed-point number (fx32) on the DS, and its
// int is a wrapping 32-bit integer (see docs/decisions.md). Vector2 is a
// pair of fx32. These functions give Godot's operators, Vector2 methods and
// global math functions on those types. Where Godot would give NaN or
// infinity, they give a finite value instead, and say so below.
//
// The file builds on the DS, where it uses the hardware divider and square
// root unit, and on a desktop compiler, so the host can test it.

#ifndef GDDS_MATH_H
#define GDDS_MATH_H

#include <stdbool.h>
#include <stdint.h>

// 20.12 fixed point: 4096 is 1.0.
typedef int32_t fx32;
#define FX_SHIFT 12
#define FX_ONE   (1 << FX_SHIFT)
#define FX(n)    ((fx32)((n) * FX_ONE))

// int to float, and float to int, which truncates toward zero like Godot.
#define GD_I2F(i) ((fx32)((uint32_t)(i) << FX_SHIFT))
#define GD_F2I(f) ((int32_t)((f) / FX_ONE))

typedef struct {
    fx32 x, y;
} gd_vector2;

// Seed the random number generator. gdds_init() seeds it from the clock.
void gd_math_seed(uint32_t seed);

// Operators. Division by zero gives the largest value with the dividend's
// sign for floats (Godot gives infinity) and 0 for ints (an error in
// Godot). The `%` of floats by zero gives 0.
fx32 gd_fmul(fx32 a, fx32 b);
fx32 gd_fdiv(fx32 a, fx32 b);
fx32 gd_fmod(fx32 a, fx32 b);
int32_t gd_idiv(int32_t a, int32_t b);
int32_t gd_imod(int32_t a, int32_t b);
int32_t gd_ipow(int32_t base, int32_t exp);

static inline gd_vector2 gd_v2(fx32 x, fx32 y)
{
    gd_vector2 v = { x, y };
    return v;
}

static inline gd_vector2 gd_v2_add(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(a.x + b.x, a.y + b.y);
}

static inline gd_vector2 gd_v2_sub(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(a.x - b.x, a.y - b.y);
}

static inline gd_vector2 gd_v2_neg(gd_vector2 a)
{
    return gd_v2(-a.x, -a.y);
}

static inline bool gd_v2_eq(gd_vector2 a, gd_vector2 b)
{
    return a.x == b.x && a.y == b.y;
}

static inline bool gd_v2_is_zero(gd_vector2 a)
{
    return a.x == 0 && a.y == 0;
}

gd_vector2 gd_v2_mul(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_div(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_mulf(gd_vector2 a, fx32 b);
gd_vector2 gd_v2_divf(gd_vector2 a, fx32 b);

// Vector2 methods.
gd_vector2 gd_v2_abs(gd_vector2 v);
gd_vector2 gd_v2_ceil(gd_vector2 v);
gd_vector2 gd_v2_clamp(gd_vector2 v, gd_vector2 lo, gd_vector2 hi);
gd_vector2 gd_v2_clampf(gd_vector2 v, fx32 lo, fx32 hi);
fx32 gd_v2_cross(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_direction_to(gd_vector2 from, gd_vector2 to);
fx32 gd_v2_distance_squared_to(gd_vector2 a, gd_vector2 b);
fx32 gd_v2_distance_to(gd_vector2 a, gd_vector2 b);
fx32 gd_v2_dot(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_floor(gd_vector2 v);
bool gd_v2_is_zero_approx(gd_vector2 v);
fx32 gd_v2_length(gd_vector2 v);
fx32 gd_v2_length_squared(gd_vector2 v);
gd_vector2 gd_v2_lerp(gd_vector2 from, gd_vector2 to, fx32 weight);
gd_vector2 gd_v2_limit_length(gd_vector2 v, fx32 length);
gd_vector2 gd_v2_max(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_maxf(gd_vector2 v, fx32 f);
gd_vector2 gd_v2_min(gd_vector2 a, gd_vector2 b);
gd_vector2 gd_v2_minf(gd_vector2 v, fx32 f);
gd_vector2 gd_v2_move_toward(gd_vector2 from, gd_vector2 to, fx32 delta);
gd_vector2 gd_v2_normalized(gd_vector2 v);
gd_vector2 gd_v2_orthogonal(gd_vector2 v);
gd_vector2 gd_v2_rotated(gd_vector2 v, fx32 angle);
gd_vector2 gd_v2_round(gd_vector2 v);
gd_vector2 gd_v2_sign(gd_vector2 v);

// Global functions. Square roots of negative numbers give 0 (Godot gives
// NaN). randi() gives 0 to 2^31 - 1, as ints are 32-bit.
fx32 gd_absf(fx32 x);
int32_t gd_absi(int32_t x);
fx32 gd_ceilf(fx32 x);
int32_t gd_ceili(fx32 x);
fx32 gd_clampf(fx32 v, fx32 lo, fx32 hi);
int32_t gd_clampi(int32_t v, int32_t lo, int32_t hi);
fx32 gd_cos(fx32 x);
fx32 gd_deg_to_rad(fx32 x);
fx32 gd_floorf(fx32 x);
int32_t gd_floori(fx32 x);
fx32 gd_fposmod(fx32 x, fx32 y);
bool gd_is_equal_approx(fx32 a, fx32 b);
bool gd_is_zero_approx(fx32 x);
fx32 gd_lerpf(fx32 from, fx32 to, fx32 weight);
fx32 gd_maxf(fx32 a, fx32 b);
int32_t gd_maxi(int32_t a, int32_t b);
fx32 gd_minf(fx32 a, fx32 b);
int32_t gd_mini(int32_t a, int32_t b);
fx32 gd_move_toward(fx32 from, fx32 to, fx32 delta);
int32_t gd_posmod(int32_t x, int32_t y);
fx32 gd_rad_to_deg(fx32 x);
fx32 gd_randf(void);
fx32 gd_randf_range(fx32 from, fx32 to);
int32_t gd_randi(void);
int32_t gd_randi_range(int32_t from, int32_t to);
fx32 gd_roundf(fx32 x);
int32_t gd_roundi(fx32 x);
fx32 gd_signf(fx32 x);
int32_t gd_signi(int32_t x);
fx32 gd_sin(fx32 x);
fx32 gd_sqrt(fx32 x);
fx32 gd_tan(fx32 x);
fx32 gd_wrapf(fx32 value, fx32 min, fx32 max);
int32_t gd_wrapi(int32_t value, int32_t min, int32_t max);

#endif // GDDS_MATH_H
