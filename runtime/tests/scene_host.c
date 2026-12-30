// SPDX-License-Identifier: MIT
//
// Runs a compiled scene and its scripts on the host, without graphics:
// the DS runtime's tree, script and input code, the project's generated
// scripts, and this loader in place of scene.c. Tests use it to check
// that a project's scripts behave as in Godot.
//
// Usage: scene_host <file.scn> <frames> [command]...
//   hold:<from>:<to>:<keys>   hold DS keys (libnds KEY_* bits) on frames [from, to)
//   pos:<frame>:<node>        after that frame, print the node's position
//   visible:<frame>:<node>    after that frame, print whether it is visible
//   camera:<frame>            after that frame, print the screen's centre

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "gdds/script.h"
#include "../src/internal.h"

// The BIOS LZ77 format gd2nds compresses scene files with.
static uint8_t *decompress(const uint8_t *in, size_t in_size, size_t *out_size)
{
    if (in_size < 4 || in[0] != 0x10)
        return NULL;
    size_t size = in[1] | (in[2] << 8) | (in[3] << 16);
    uint8_t *out = malloc(size + 4);
    size_t i = 4, o = 0;
    while (o < size && i < in_size)
    {
        uint8_t flags = in[i++];
        for (int bit = 7; bit >= 0 && o < size && i < in_size; bit--)
        {
            if (!(flags & (1 << bit)))
            {
                out[o++] = in[i++];
                continue;
            }
            int len = (in[i] >> 4) + 3;
            int disp = (((in[i] & 15) << 8) | in[i + 1]) + 1;
            i += 2;
            for (int k = 0; k < len && o < size; k++, o++)
                out[o] = out[o - disp];
        }
    }
    *out_size = size;
    return out;
}

static int find(const char *name)
{
    int n = gd_scene_find_node(name);
    if (n < 0)
    {
        fprintf(stderr, "no node %s\n", name);
        exit(2);
    }
    return n;
}

int main(int argc, char **argv)
{
    if (argc < 3)
        return 2;
    FILE *f = fopen(argv[1], "rb");
    if (f == NULL)
        return 2;
    static uint8_t packed[1 << 20];
    size_t packed_size = fread(packed, 1, sizeof(packed), f);
    fclose(f);
    size_t size;
    uint8_t *data = decompress(packed, packed_size, &size);
    const gd_scene_header *h = (const gd_scene_header *)data;
    const char *message;
    if (data == NULL || h->version != GD_SCENE_VERSION || !gd__scripts_validate(h, &message))
    {
        fprintf(stderr, "bad scene file\n");
        return 2;
    }

    gd__load_nodes(h);
    gd__cameras_load(h);
    if (!gd__scripts_load(h))
        return 2;
    gd__scripts_ready();

    int frames = atoi(argv[2]);
    for (int frame = 0; frame < frames; frame++)
    {
        uint32_t keys = 0;
        for (int i = 3; i < argc; i++)
        {
            int from, to;
            unsigned mask;
            if (sscanf(argv[i], "hold:%d:%d:%u", &from, &to, &mask) == 3 && frame >= from &&
                frame < to)
                keys |= mask;
        }
        gd__input_update(keys);
        gd_scene_process();
        gd__update_globals();
        gd__camera_update();

        for (int i = 3; i < argc; i++)
        {
            int at;
            char name[64];
            if (sscanf(argv[i], "camera:%d", &at) == 1 && at == frame)
            {
                gd_vector2 half = { FX(GDDS_SCREEN_WIDTH / 2), FX(GDDS_SCREEN_HEIGHT / 2) };
                printf("%d camera ", frame);
                gd_print_vector2(gd_v2_add(gd__camera_origin(), half));
                gd_print_end();
            }
            if (sscanf(argv[i], "pos:%d:%63s", &at, name) == 2 && at == frame)
            {
                printf("%d %s ", frame, name);
                gd_print_vector2(gd_node2d_get_position(find(name)));
                gd_print_end();
            }
            if (sscanf(argv[i], "visible:%d:%63s", &at, name) == 2 && at == frame)
            {
                printf("%d %s ", frame, name);
                gd_print_bool(gd_canvas_item_is_visible(find(name)));
                gd_print_end();
            }
        }
    }
    return 0;
}
