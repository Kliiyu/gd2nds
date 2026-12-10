// SPDX-License-Identifier: MIT
//
// Fixed-point math for compiled GDScript. See gdds/math.h.

#include <limits.h>

#include "gdds/math.h"

#ifdef __NDS__
#include <nds.h>
#else
#include <math.h>
#endif

#define FRAC_MASK (FX_ONE - 1)

static inline fx32 saturate(int64_t v)
{
    if (v > INT32_MAX)
        return INT32_MAX;
    if (v < INT32_MIN)
        return INT32_MIN;
    return (fx32)v;
}

// num / den for a 64-bit numerator, truncating toward zero. den != 0.
static inline int64_t div64_32(int64_t num, int32_t den)
{
#ifdef __NDS__
    // The hardware divider gives a 32-bit quotient: use it when that fits.
    int64_t limit = ((int64_t)1 << 31) * (den < 0 ? -(int64_t)den : den);
    if (num > -limit && num < limit)
        return div64(num, den);
#endif
    return num / den;
}

static inline uint32_t isqrt64(uint64_t n)
{
#ifdef __NDS__
    return sqrt64(n);
#else
    uint64_t r = 0;
    uint64_t bit = (uint64_t)1 << 62;
    while (bit > n)
        bit >>= 2;
    while (bit != 0)
    {
        if (n >= r + bit)
        {
            n -= r + bit;
            r = (r >> 1) + bit;
        }
        else
        {
            r >>= 1;
        }
        bit >>= 2;
    }
    return (uint32_t)r;
#endif
}

// Operators

fx32 gd_fmul(fx32 a, fx32 b)
{
    return (fx32)(((int64_t)a * b) >> FX_SHIFT);
}

fx32 gd_fdiv(fx32 a, fx32 b)
{
    if (b == 0)
        return a > 0 ? INT32_MAX : (a < 0 ? INT32_MIN : 0);
    return saturate(div64_32((int64_t)a << FX_SHIFT, b));
}

fx32 gd_fmod(fx32 a, fx32 b)
{
    // Raw remainders are fixed-point remainders, with the dividend's sign
    // as in C's fmod().
    if (b == 0 || (b == -1 && a == INT32_MIN))
        return 0;
    return a % b;
}

int32_t gd_idiv(int32_t a, int32_t b)
{
    if (b == 0)
        return 0;
    if (b == -1)
        return (int32_t)(0u - (uint32_t)a);
    return a / b;
}

int32_t gd_imod(int32_t a, int32_t b)
{
    if (b == 0 || b == -1)
        return 0;
    return a % b;
}

int32_t gd_ipow(int32_t base, int32_t exp)
{
    if (exp < 0)
    {
        if (base == 1)
            return 1;
        if (base == -1)
            return (exp & 1) ? -1 : 1;
        return 0;
    }
    uint32_t result = 1;
    uint32_t b = (uint32_t)base;
    while (exp != 0)
    {
        if (exp & 1)
            result *= b;
        b *= b;
        exp >>= 1;
    }
    return (int32_t)result;
}

gd_vector2 gd_v2_mul(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(gd_fmul(a.x, b.x), gd_fmul(a.y, b.y));
}

gd_vector2 gd_v2_div(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(gd_fdiv(a.x, b.x), gd_fdiv(a.y, b.y));
}

gd_vector2 gd_v2_mulf(gd_vector2 a, fx32 b)
{
    return gd_v2(gd_fmul(a.x, b), gd_fmul(a.y, b));
}

gd_vector2 gd_v2_divf(gd_vector2 a, fx32 b)
{
    return gd_v2(gd_fdiv(a.x, b), gd_fdiv(a.y, b));
}

// Global functions

fx32 gd_absf(fx32 x)
{
    return x < 0 ? -x : x;
}

int32_t gd_absi(int32_t x)
{
    return x < 0 ? (int32_t)(0u - (uint32_t)x) : x;
}

fx32 gd_floorf(fx32 x)
{
    return x & ~FRAC_MASK;
}

int32_t gd_floori(fx32 x)
{
    return x >> FX_SHIFT;
}

fx32 gd_ceilf(fx32 x)
{
    return (fx32)(((int64_t)x + FRAC_MASK) & ~(int64_t)FRAC_MASK);
}

int32_t gd_ceili(fx32 x)
{
    return (int32_t)(((int64_t)x + FRAC_MASK) >> FX_SHIFT);
}

// Halves round away from zero, as in Godot.
fx32 gd_roundf(fx32 x)
{
    if (x >= 0)
        return (fx32)(((int64_t)x + FX_ONE / 2) & ~(int64_t)FRAC_MASK);
    return (fx32)-((-(int64_t)x + FX_ONE / 2) & ~(int64_t)FRAC_MASK);
}

int32_t gd_roundi(fx32 x)
{
    return gd_roundf(x) / FX_ONE;
}

fx32 gd_clampf(fx32 v, fx32 lo, fx32 hi)
{
    return v < lo ? lo : (v > hi ? hi : v);
}

int32_t gd_clampi(int32_t v, int32_t lo, int32_t hi)
{
    return v < lo ? lo : (v > hi ? hi : v);
}

fx32 gd_maxf(fx32 a, fx32 b)
{
    return a > b ? a : b;
}

int32_t gd_maxi(int32_t a, int32_t b)
{
    return a > b ? a : b;
}

fx32 gd_minf(fx32 a, fx32 b)
{
    return a < b ? a : b;
}

int32_t gd_mini(int32_t a, int32_t b)
{
    return a < b ? a : b;
}

fx32 gd_signf(fx32 x)
{
    return x > 0 ? FX_ONE : (x < 0 ? -FX_ONE : 0);
}

int32_t gd_signi(int32_t x)
{
    return x > 0 ? 1 : (x < 0 ? -1 : 0);
}

int32_t gd_posmod(int32_t x, int32_t y)
{
    if (y == 0 || y == -1)
        return 0;
    int32_t r = x % y;
    if ((r < 0 && y > 0) || (r > 0 && y < 0))
        r += y;
    return r;
}

fx32 gd_fposmod(fx32 x, fx32 y)
{
    return gd_posmod(x, y);
}

fx32 gd_lerpf(fx32 from, fx32 to, fx32 weight)
{
    return from + gd_fmul(to - from, weight);
}

fx32 gd_move_toward(fx32 from, fx32 to, fx32 delta)
{
    int64_t d = (int64_t)to - from;
    if ((d < 0 ? -d : d) <= delta)
        return to;
    return d > 0 ? from + delta : from - delta;
}

fx32 gd_wrapf(fx32 value, fx32 min, fx32 max)
{
    fx32 range = max - min;
    if (range == 0)
        return min;
    return min + gd_posmod(value - min, range);
}

int32_t gd_wrapi(int32_t value, int32_t min, int32_t max)
{
    return gd_wrapf(value, min, max);
}

// A float is close enough to another if it is within one step of 20.12
// fixed point (about 0.00024), or about 1/16384 of its size for big ones.
bool gd_is_equal_approx(fx32 a, fx32 b)
{
    int64_t d = (int64_t)a - b;
    int64_t tolerance = gd_absf(a) >> 14;
    if (tolerance < 1)
        tolerance = 1;
    return (d < 0 ? -d : d) <= tolerance;
}

bool gd_is_zero_approx(fx32 x)
{
    return x >= -1 && x <= 1;
}

fx32 gd_sqrt(fx32 x)
{
    if (x <= 0)
        return 0;
    return (fx32)isqrt64((uint64_t)x << FX_SHIFT);
}

// Radians in 20.12 to and from degrees. The constants are pi/180 * 2^32
// and 180/pi * 2^16.
fx32 gd_deg_to_rad(fx32 x)
{
    return (fx32)(((int64_t)x * 74961321) >> 32);
}

fx32 gd_rad_to_deg(fx32 x)
{
    return saturate(((int64_t)x * 3754937) >> 16);
}

#ifdef __NDS__
// libnds's trigonometry takes angles where 32768 is a full turn. A radian
// in 20.12 is 4096 raw units, and a full turn is 2 pi radians, so the
// angle is raw * 32768 / (2 pi * 4096) = raw * 4 / pi; 4 / pi is
// 83443 / 2^16.
static inline int16_t lerp_angle(fx32 x)
{
    return (int16_t)((((int64_t)x * 83443) >> 16) & 0x7FFF);
}

fx32 gd_sin(fx32 x)
{
    return sinLerp(lerp_angle(x));
}

fx32 gd_cos(fx32 x)
{
    return cosLerp(lerp_angle(x));
}

fx32 gd_tan(fx32 x)
{
    return tanLerp(lerp_angle(x));
}
#else
static inline double to_double(fx32 x)
{
    return (double)x / FX_ONE;
}

static inline fx32 from_double(double d)
{
    d = d * FX_ONE;
    if (d > INT32_MAX)
        return INT32_MAX;
    if (d < INT32_MIN)
        return INT32_MIN;
    return (fx32)(d < 0 ? d - 0.5 : d + 0.5);
}

fx32 gd_sin(fx32 x)
{
    return from_double(sin(to_double(x)));
}

fx32 gd_cos(fx32 x)
{
    return from_double(cos(to_double(x)));
}

fx32 gd_tan(fx32 x)
{
    return from_double(tan(to_double(x)));
}
#endif

// Random numbers, with xorshift32.

static uint32_t rand_state = 0x2545F491u;

void gd_math_seed(uint32_t seed)
{
    rand_state = seed != 0 ? seed : 0x2545F491u;
}

static uint32_t next_rand(void)
{
    uint32_t x = rand_state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    rand_state = x;
    return x;
}

int32_t gd_randi(void)
{
    return (int32_t)(next_rand() >> 1);
}

fx32 gd_randf(void)
{
    return (fx32)(next_rand() >> (32 - FX_SHIFT));
}

fx32 gd_randf_range(fx32 from, fx32 to)
{
    return from + gd_fmul(to - from, gd_randf());
}

int32_t gd_randi_range(int32_t from, int32_t to)
{
    if (from > to)
    {
        int32_t t = from;
        from = to;
        to = t;
    }
    uint32_t span = (uint32_t)to - (uint32_t)from + 1u;
    if (span == 0)
        return (int32_t)next_rand();
    return (int32_t)((uint32_t)from + next_rand() % span);
}

// Vector2 methods

static inline fx32 length_of(int64_t x, int64_t y)
{
    return saturate(isqrt64((uint64_t)(x * x) + (uint64_t)(y * y)));
}

gd_vector2 gd_v2_abs(gd_vector2 v)
{
    return gd_v2(gd_absf(v.x), gd_absf(v.y));
}

gd_vector2 gd_v2_ceil(gd_vector2 v)
{
    return gd_v2(gd_ceilf(v.x), gd_ceilf(v.y));
}

gd_vector2 gd_v2_floor(gd_vector2 v)
{
    return gd_v2(gd_floorf(v.x), gd_floorf(v.y));
}

gd_vector2 gd_v2_round(gd_vector2 v)
{
    return gd_v2(gd_roundf(v.x), gd_roundf(v.y));
}

gd_vector2 gd_v2_sign(gd_vector2 v)
{
    return gd_v2(gd_signf(v.x), gd_signf(v.y));
}

gd_vector2 gd_v2_clamp(gd_vector2 v, gd_vector2 lo, gd_vector2 hi)
{
    return gd_v2(gd_clampf(v.x, lo.x, hi.x), gd_clampf(v.y, lo.y, hi.y));
}

gd_vector2 gd_v2_clampf(gd_vector2 v, fx32 lo, fx32 hi)
{
    return gd_v2(gd_clampf(v.x, lo, hi), gd_clampf(v.y, lo, hi));
}

gd_vector2 gd_v2_max(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(gd_maxf(a.x, b.x), gd_maxf(a.y, b.y));
}

gd_vector2 gd_v2_maxf(gd_vector2 v, fx32 f)
{
    return gd_v2(gd_maxf(v.x, f), gd_maxf(v.y, f));
}

gd_vector2 gd_v2_min(gd_vector2 a, gd_vector2 b)
{
    return gd_v2(gd_minf(a.x, b.x), gd_minf(a.y, b.y));
}

gd_vector2 gd_v2_minf(gd_vector2 v, fx32 f)
{
    return gd_v2(gd_minf(v.x, f), gd_minf(v.y, f));
}

fx32 gd_v2_cross(gd_vector2 a, gd_vector2 b)
{
    return saturate(((int64_t)a.x * b.y - (int64_t)a.y * b.x) >> FX_SHIFT);
}

fx32 gd_v2_dot(gd_vector2 a, gd_vector2 b)
{
    return saturate(((int64_t)a.x * b.x + (int64_t)a.y * b.y) >> FX_SHIFT);
}

fx32 gd_v2_length(gd_vector2 v)
{
    return length_of(v.x, v.y);
}

fx32 gd_v2_length_squared(gd_vector2 v)
{
    return gd_v2_dot(v, v);
}

fx32 gd_v2_distance_to(gd_vector2 a, gd_vector2 b)
{
    return length_of((int64_t)b.x - a.x, (int64_t)b.y - a.y);
}

fx32 gd_v2_distance_squared_to(gd_vector2 a, gd_vector2 b)
{
    int64_t x = (int64_t)b.x - a.x;
    int64_t y = (int64_t)b.y - a.y;
    uint64_t sum = (uint64_t)(x * x) + (uint64_t)(y * y);
    return saturate((int64_t)(sum >> FX_SHIFT));
}

// v scaled to `length`, given its current length `len` (> 0).
static inline gd_vector2 scale_to(int64_t x, int64_t y, fx32 len, fx32 length)
{
    return gd_v2(saturate(div64_32(x * length, len)), saturate(div64_32(y * length, len)));
}

gd_vector2 gd_v2_normalized(gd_vector2 v)
{
    fx32 len = gd_v2_length(v);
    if (len == 0)
        return gd_v2(0, 0);
    return scale_to(v.x, v.y, len, FX_ONE);
}

gd_vector2 gd_v2_direction_to(gd_vector2 from, gd_vector2 to)
{
    return gd_v2_normalized(gd_v2_sub(to, from));
}

bool gd_v2_is_zero_approx(gd_vector2 v)
{
    return gd_is_zero_approx(v.x) && gd_is_zero_approx(v.y);
}

gd_vector2 gd_v2_lerp(gd_vector2 from, gd_vector2 to, fx32 weight)
{
    return gd_v2(gd_lerpf(from.x, to.x, weight), gd_lerpf(from.y, to.y, weight));
}

gd_vector2 gd_v2_limit_length(gd_vector2 v, fx32 length)
{
    fx32 len = gd_v2_length(v);
    if (len > 0 && length < len)
        return scale_to(v.x, v.y, len, length);
    return v;
}

gd_vector2 gd_v2_move_toward(gd_vector2 from, gd_vector2 to, fx32 delta)
{
    int64_t x = (int64_t)to.x - from.x;
    int64_t y = (int64_t)to.y - from.y;
    fx32 len = length_of(x, y);
    if (len <= delta || len == 0)
        return to;
    gd_vector2 step = scale_to(x, y, len, delta);
    return gd_v2_add(from, step);
}

gd_vector2 gd_v2_orthogonal(gd_vector2 v)
{
    return gd_v2(v.y, -v.x);
}

gd_vector2 gd_v2_rotated(gd_vector2 v, fx32 angle)
{
    fx32 s = gd_sin(angle);
    fx32 c = gd_cos(angle);
    return gd_v2(saturate(((int64_t)v.x * c - (int64_t)v.y * s) >> FX_SHIFT),
                 saturate(((int64_t)v.x * s + (int64_t)v.y * c) >> FX_SHIFT));
}
