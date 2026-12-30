// SPDX-License-Identifier: MIT
//
// Host test for runtime/src/tilemap.c and order.c.
// crates/gd2nds/tests/runtime.rs builds and runs it.

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../src/internal.h"

gd_node gd__nodes[GD_MAX_NODES];
int gd__node_count;

static int failures;

static void same(const char *what, long got, long want)
{
    if (got != want && failures++ < 20)
        printf("FAIL %s: got %ld, want %ld\n", what, got, want);
}

// ---------------------------------------------------------------------------
// Streaming

#define MAP_W 150
#define MAP_H 70
#define MAP_X (-20)
#define MAP_Y (-7)

static struct {
    gd_scene_header h;
    gd_layer_desc layers[2];
    uint16_t map[MAP_W * MAP_H];
} file;

static long map_at(int tx, int ty)
{
    int col = tx - MAP_X, row = ty - MAP_Y;
    if (col < 0 || col >= MAP_W || row < 0 || row >= MAP_H)
        return 0;
    return file.map[row * MAP_W + col];
}

// What the DS shows at a screen pixel with the layer's node at (x, y): the
// background scrolls by (-x, -y) and wraps around at 512x256.
static long shown_at(int layer, int x, int y, int sx, int sy)
{
    int px = (sx - x) & 511, py = (sy - y) & 255;
    int tx = px >> 3, ty = py >> 3;
    return gd__screen_maps[layer][(tx >= 32 ? 1024 : 0) + ty * 32 + (tx & 31)];
}

static void check_view(int layer, int x, int y)
{
    // Every tile on screen shows at a corner of an 8 pixel grid, or at the
    // screen's last pixels.
    for (int sy = 0; sy < 200; sy += 8)
        for (int sx = 0; sx < 264; sx += 8)
        {
            int cx = sx < 256 ? sx : 255, cy = sy < 192 ? sy : 191;
            same("tile on screen", shown_at(layer, x, y, cx, cy),
                 map_at((cx - x) >> 3, (cy - y) >> 3));
        }
}

static void test_streaming(void)
{
    file.h.layer_count = 2;
    file.h.layers_off = (uint32_t)((char *)file.layers - (char *)&file);
    file.h.maps_off = (uint32_t)((char *)file.map - (char *)&file);
    for (int i = 0; i < 2; i++)
        file.layers[i] = (gd_layer_desc){ .x = MAP_X, .y = MAP_Y, .width = MAP_W, .height = MAP_H };
    for (int i = 0; i < MAP_W * MAP_H; i++)
        file.map[i] = (uint16_t)(i + 1);

    gd__layers_load(&file.h);
    same("first view", gd__layer_stream(0, 0, 0), 1);
    check_view(0, 0, 0);
    same("same tiles", gd__layer_stream(0, 0, 0), 0);
    same("one pixel right", gd__layer_stream(0, -1, 0), 0);
    same("one pixel left", gd__layer_stream(0, 1, 0), 1);
    check_view(0, 1, 0);

    // Wander about, mostly in small steps and sometimes in big jumps.
    srand(4);
    int x = 0, y = 0;
    for (int i = 0; i < 4000; i++)
    {
        int reach = i % 50 == 0 ? 900 : i % 7 == 0 ? 60 : 9;
        x += rand() % (2 * reach + 1) - reach;
        y += rand() % (2 * reach + 1) - reach;
        if (x < -1300 || x > 500)
            x = 0;
        if (y < -700 || y > 300)
            y = 0;
        gd__layer_stream(0, x, y);
        check_view(0, x, y);
    }

    // The other layer has its own view.
    gd__layer_stream(1, -64, -32);
    check_view(1, -64, -32);
    check_view(0, x, y);
}

// ---------------------------------------------------------------------------
// Draw order

static struct {
    gd_scene_header h;
    gd_layer_desc layers[3];
    gd_sprite_desc sprites[3];
} order;

static void check_order(const char *what, const char *want)
{
    char got[16] = "";
    gd__order_sort();
    for (int i = 0; i < gd__draw_count; i++)
    {
        got[i * 2] = gd__draw_items[i].is_layer ? 'L' : 'S';
        got[i * 2 + 1] = (char)('0' + gd__draw_items[i].index);
    }
    if (strcmp(got, want) != 0)
    {
        printf("FAIL %s: got %s, want %s\n", what, got, want);
        failures++;
    }
}

static void test_order(void)
{
    // Nodes 1 to 5: sprite 0, layer 0, sprite 1, a TileMap with layers 1
    // and 2, sprite 2.
    gd__node_count = 6;
    order.h.layer_count = 3;
    order.h.sprite_count = 3;
    order.h.layers_off = (uint32_t)((char *)order.layers - (char *)&order);
    order.h.sprites_off = (uint32_t)((char *)order.sprites - (char *)&order);
    order.layers[0].node = 2;
    order.layers[1].node = order.layers[2].node = 4;
    order.sprites[0].node = 1;
    order.sprites[1].node = 3;
    order.sprites[2].node = 5;

    gd__order_load(&order.h);
    check_order("tree order", "S2L2L1S1L0S0");
    gd__nodes[1].z_global = 5;
    check_order("z in front", "S0S2L2L1S1L0");
    gd__nodes[4].z_global = -4096;
    check_order("z behind", "S0S2S1L0L2L1");
    gd__nodes[1].z_global = gd__nodes[4].z_global = 0;
    check_order("back again", "S2L2L1S1L0S0");
    order.layers[1].z_index = 1;
    gd__order_load(&order.h);
    check_order("a layer's own z", "L1S2L2S1L0S0");
}

static void test_priorities(void)
{
    gd_priorities p = { 0 };
    same("sprite in front", gd__sprite_priority(&p), 0);
    same("layer behind it", gd__layer_priority(&p), 0);
    same("a second layer", gd__layer_priority(&p), 0);
    same("a sprite behind both", gd__sprite_priority(&p), 1);
    same("and another", gd__sprite_priority(&p), 1);
    same("a third layer", gd__layer_priority(&p), 1);
    same("layers so far", p.layers, 3);

    p = (gd_priorities){ 0 };
    for (int i = 0; i < 4; i++)
    {
        same("alternating layer", gd__layer_priority(&p), i);
        same("alternating sprite", gd__sprite_priority(&p), i < 3 ? i + 1 : 3);
    }
}

int main(void)
{
    test_streaming();
    test_order();
    test_priorities();
    if (failures == 0)
        printf("tilemap: all passed\n");
    return failures != 0;
}
