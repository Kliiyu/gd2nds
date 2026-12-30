// SPDX-License-Identifier: MIT
//
// Draw order: which sprite or tile layer is in front of which. Godot draws
// by z_index, then in tree order. The DS has four priorities that sprites
// and backgrounds share: at the same priority sprites are in front of
// backgrounds, a lower OAM slot is in front among sprites, and a lower BG
// number among backgrounds. Nothing here touches DS hardware, so the host
// can build it for tests.

#include "internal.h"

gd_draw_item gd__draw_items[GD_MAX_DRAW_ITEMS];
int gd__draw_count;

void gd__order_load(const gd_scene_header *h)
{
    const uint8_t *base = (const uint8_t *)h;
    const gd_layer_desc *layers = (const gd_layer_desc *)(base + h->layers_off);
    const gd_sprite_desc *sprites = (const gd_sprite_desc *)(base + h->sprites_off);

    gd__draw_count = 0;
    for (int i = 0; i < h->layer_count; i++)
        gd__draw_items[gd__draw_count++] =
            (gd_draw_item){ layers[i].node, layers[i].z_index, i, true };
    for (int i = 0; i < h->sprite_count; i++)
        gd__draw_items[gd__draw_count++] = (gd_draw_item){ sprites[i].node, 0, i, false };
}

// Bigger is further in front. A node's layers, in a TileMap, stack in order.
static int32_t draw_key(const gd_draw_item *item)
{
    int32_t z = gd__nodes[item->node].z_global + item->z_index;
    return z * (GD_MAX_NODES * GD_MAX_LAYERS) + item->node * GD_MAX_LAYERS +
           (item->is_layer ? item->index : 0);
}

void gd__order_sort(void)
{
    // The order rarely changes between frames, so an insertion sort that
    // starts from the last one is close to a single pass.
    static int32_t keys[GD_MAX_DRAW_ITEMS];
    for (int i = 0; i < gd__draw_count; i++)
    {
        gd_draw_item item = gd__draw_items[i];
        int32_t key = draw_key(&item);
        int j = i;
        for (; j > 0 && keys[j - 1] < key; j--)
        {
            gd__draw_items[j] = gd__draw_items[j - 1];
            keys[j] = keys[j - 1];
        }
        gd__draw_items[j] = item;
        keys[j] = key;
    }
}

int gd__sprite_priority(gd_priorities *p)
{
    // A sprite is in front of the layers at its priority, so to be behind
    // the last layer it needs the next one. gd2nds warns at build time
    // about scenes that run out.
    if (p->has_layer && p->priority < 3)
    {
        p->priority++;
        p->has_layer = false;
    }
    return p->priority;
}

int gd__layer_priority(gd_priorities *p)
{
    // Behind the sprites at this priority already, and behind the last
    // layer thanks to its higher BG number.
    p->layers++;
    p->has_layer = true;
    return p->priority;
}
