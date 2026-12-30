// SPDX-License-Identifier: MIT
//
// Tile layers. A layer can be far bigger than a DS background, so each one
// gets a 64x32 screen map that wraps around, and the tiles that scroll into
// view are written over the ones that left. Nothing here touches DS
// hardware, so the host can build it for tests; scene.c copies the screen
// maps to VRAM.

#include <string.h>

#include "internal.h"

// The tiles that can show at once: the screen is 32x24, and one more each
// way when the scroll is not on a tile boundary.
#define VIEW_W 33
#define VIEW_H 25

uint16_t gd__screen_maps[GD_MAX_LAYERS][GD_SCREEN_MAP_SIZE] __attribute__((aligned(32)));

static const gd_layer_desc *descs;
static const uint8_t *maps;

// The view each screen map holds: its top-left tile, from the node.
static struct {
    bool loaded;
    int x, y;
} views[GD_MAX_LAYERS];

void gd__layers_load(const gd_scene_header *h)
{
    const uint8_t *base = (const uint8_t *)h;
    descs = (const gd_layer_desc *)(base + h->layers_off);
    maps = base + h->maps_off;
    memset(gd__screen_maps, 0, sizeof(gd__screen_maps));
    memset(views, 0, sizeof(views));
}

// Tile 0 is empty in every tile set gd2nds makes, for outside the map.
static void copy_tiles(int layer, int x, int y, int count)
{
    const gd_layer_desc *d = &descs[layer];
    const uint16_t *map = (const uint16_t *)(maps + d->map_offset);
    int row = y - d->y;
    const uint16_t *src = row >= 0 && row < d->height ? map + row * d->width : NULL;
    uint16_t *screen = gd__screen_maps[layer] + (y & 31) * 32;

    for (int i = 0; i < count; i++, x++)
    {
        int col = x - d->x;
        uint16_t entry = src != NULL && col >= 0 && col < d->width ? src[col] : 0;
        screen[(x & 31) + ((x & 32) ? 32 * 32 : 0)] = entry;
    }
}

bool gd__layer_stream(int layer, int x, int y)
{
    // The tile at the screen's top-left; >> rounds down for negatives too.
    int tx = -x >> 3;
    int ty = -y >> 3;
    if (views[layer].loaded && views[layer].x == tx && views[layer].y == ty)
        return false;

    int dx = tx - views[layer].x;
    int dy = ty - views[layer].y;
    bool all = !views[layer].loaded || dx <= -VIEW_W || dx >= VIEW_W || dy <= -VIEW_H ||
               dy >= VIEW_H;
    for (int row = 0; row < VIEW_H; row++)
    {
        // Rows that were in view only need the columns that came in.
        if (all || row + dy < 0 || row + dy >= VIEW_H)
            copy_tiles(layer, tx, ty + row, VIEW_W);
        else if (dx > 0)
            copy_tiles(layer, tx + VIEW_W - dx, ty + row, dx);
        else if (dx < 0)
            copy_tiles(layer, tx, ty + row, -dx);
    }
    views[layer].loaded = true;
    views[layer].x = tx;
    views[layer].y = ty;
    return true;
}
