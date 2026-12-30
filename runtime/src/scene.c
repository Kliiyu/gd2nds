// SPDX-License-Identifier: MIT
//
// Loading scene files from NitroFS, and drawing: sprites with OAM, and
// tile layers with the main engine's backgrounds.

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <nds.h>

#include "gdds/gdds.h"
#include "gdds/scene_format.h"
#include "internal.h"

#define GD_MAX_SPRITES  128
#define GD_MAX_AFFINE   32

typedef struct {
    uint16_t frame;
    uint16_t timer;
    bool playing;
} gd_sprite_state;

// The current scene: its decompressed file, which the tables below point
// into, and the live state built from it.
static uint8_t *scene_data;
static const gd_scene_header *header;
static const gd_sprite_desc *sprite_descs;
static const gd_frame *frames;
static const gd_graphic *graphics;
static const gd_layer_desc *layer_descs;

static gd_sprite_state sprite_state[GD_MAX_SPRITES];

static char error_message[256];

static bool fail(const char *format, const char *detail)
{
    snprintf(error_message, sizeof(error_message), format, detail);
    return false;
}

const char *gd_scene_error(void)
{
    return error_message;
}

// ---------------------------------------------------------------------------
// Fixed-point helpers

static inline fx32 fx_mul(fx32 a, fx32 b)
{
    return (fx32)(((int64_t)a * b) >> FX_SHIFT);
}

// Round to the nearest whole pixel. Halves round down, as they do for GPUs
// and so for Godot: a pixel is covered if its centre is on the left edge.
static inline int fx_round(fx32 v)
{
    return (v + FX_ONE / 2 - 1) >> FX_SHIFT;
}

static inline bool is_translation(const gd_transform *t)
{
    return t->x_x == FX_ONE && t->x_y == 0 && t->y_x == 0 && t->y_y == FX_ONE;
}

// ---------------------------------------------------------------------------
// Loading

static SpriteSize shape_size(int w, int h)
{
    switch ((w << 8) | h)
    {
        case (8 << 8) | 8:   return SpriteSize_8x8;
        case (16 << 8) | 16: return SpriteSize_16x16;
        case (32 << 8) | 32: return SpriteSize_32x32;
        case (64 << 8) | 64: return SpriteSize_64x64;
        case (16 << 8) | 8:  return SpriteSize_16x8;
        case (32 << 8) | 8:  return SpriteSize_32x8;
        case (32 << 8) | 16: return SpriteSize_32x16;
        case (64 << 8) | 32: return SpriteSize_64x32;
        case (8 << 8) | 16:  return SpriteSize_8x16;
        case (8 << 8) | 32:  return SpriteSize_8x32;
        case (16 << 8) | 32: return SpriteSize_16x32;
        case (32 << 8) | 64: return SpriteSize_32x64;
        default:             return SpriteSize_8x8; // gd2nds never emits others
    }
}

// "res://levels/one.tscn" -> "nitro:/scenes/levels/one.scn", the way
// gd2nds names the files.
static bool nitro_path(const char *res_path, char *out, size_t size)
{
    const char *prefix = "res://";
    size_t prefix_len = strlen(prefix);
    if (strncmp(res_path, prefix, prefix_len) != 0)
        return false;
    const char *rel = res_path + prefix_len;
    size_t len = strlen(rel);
    if (len > 5 && strcmp(rel + len - 5, ".tscn") == 0)
        len -= 5;
    int n = snprintf(out, size, "nitro:/scenes/%.*s.scn", (int)len, rel);
    return n > 0 && (size_t)n < size;
}

static uint8_t *read_file(const char *path, size_t *size)
{
    FILE *f = fopen(path, "rb");
    if (f == NULL)
        return NULL;
    uint8_t *data = NULL;
    if (fseek(f, 0, SEEK_END) == 0)
    {
        long len = ftell(f);
        if (len > 4 && fseek(f, 0, SEEK_SET) == 0)
        {
            data = malloc(len);
            if (data != NULL && fread(data, 1, len, f) != (size_t)len)
            {
                free(data);
                data = NULL;
            }
            *size = len;
        }
    }
    fclose(f);
    return data;
}

// A section of `count` records of `size` bytes at `offset` fits in the file.
static bool section_fits(const gd_scene_header *h, uint32_t offset, uint32_t count,
                         uint32_t size)
{
    return offset <= h->total_size && (uint64_t)count * size <= h->total_size - offset;
}

// Check everything the runtime will index, so a bad file fails to load
// instead of reading out of bounds later.
static bool validate(const gd_scene_header *h, size_t size)
{
    if (size < sizeof(*h) || memcmp(h->magic, GD_SCENE_MAGIC, 4) != 0)
        return fail("%s is not a gd2nds scene", "the file");
    if (h->version != GD_SCENE_VERSION)
        return fail("%s was built by another gd2nds version; rebuild", "the scene");
    if (h->total_size != size)
        return fail("%s is truncated", "the scene file");
    if (h->node_count == 0 || h->node_count > GD_MAX_NODES)
        return fail("%s has too many nodes (or none)", "the scene");
    if (h->sprite_count > GD_MAX_SPRITES)
        return fail("%s has more than 128 sprites", "the scene");
    if (h->layer_count > GD_MAX_LAYERS)
        return fail("%s has more than 4 tile layers", "the scene");
    if (h->camera_count > GD_MAX_CAMERAS)
        return fail("%s has too many cameras", "the scene");
    if (h->palette_count > 256 || h->bg_palette_count > 256)
        return fail("%s has more than 256 colours", "the scene");
    if (h->vram_step_shift < 5 || h->vram_step_shift > 8 || h->vram_banks < 1 ||
        h->vram_banks > 2)
        return fail("%s has a bad VRAM plan", "the scene");
    if (!section_fits(h, h->nodes_off, h->node_count, sizeof(gd_node_desc)) ||
        !section_fits(h, h->sprites_off, h->sprite_count, sizeof(gd_sprite_desc)) ||
        !section_fits(h, h->frames_off, h->frame_count, sizeof(gd_frame)) ||
        !section_fits(h, h->graphics_off, h->graphic_count, sizeof(gd_graphic)) ||
        !section_fits(h, h->palette_off, h->palette_count, 2) ||
        !section_fits(h, h->names_off, 0, 1) || !section_fits(h, h->pixels_off, 0, 1) ||
        !section_fits(h, h->exports_off, h->export_count, sizeof(gd_export_value)) ||
        h->pixels_off < h->names_off ||
        !section_fits(h, h->layers_off, h->layer_count, sizeof(gd_layer_desc)) ||
        !section_fits(h, h->cameras_off, h->camera_count, sizeof(gd_camera_desc)) ||
        !section_fits(h, h->bg_palette_off, h->bg_palette_count, 2) ||
        !section_fits(h, h->maps_off, 0, 1) || h->bg_tiles_off > h->maps_off)
        return fail("%s has a section past its end", "the scene file");

    const uint8_t *base = (const uint8_t *)h;
    const gd_node_desc *nodes = (const gd_node_desc *)(base + h->nodes_off);
    const gd_sprite_desc *sprites = (const gd_sprite_desc *)(base + h->sprites_off);
    const gd_frame *fr = (const gd_frame *)(base + h->frames_off);
    const gd_graphic *gr = (const gd_graphic *)(base + h->graphics_off);
    uint32_t names_size = h->pixels_off - h->names_off;
    uint32_t vram_size = (1024u << h->vram_step_shift);

    for (int i = 0; i < h->node_count; i++)
    {
        // Parents come first, so a parent index is always below the node's.
        if ((nodes[i].parent != GD_NO_PARENT && nodes[i].parent >= i) ||
            nodes[i].name >= names_size)
            return fail("%s has a bad node", "the scene");
    }
    for (int i = 0; i < h->sprite_count; i++)
    {
        const gd_sprite_desc *s = &sprites[i];
        if (s->node >= h->node_count || s->frame_count == 0 ||
            s->first_frame + s->frame_count > h->frame_count ||
            s->start_frame >= s->frame_count)
            return fail("%s has a bad sprite", "the scene");
    }
    for (int i = 0; i < h->frame_count; i++)
    {
        if (fr[i].graphic >= h->graphic_count)
            return fail("%s has a bad animation frame", "the scene");
    }
    for (int i = 0; i < h->graphic_count; i++)
    {
        uint32_t bytes = gr[i].shape_w * gr[i].shape_h;
        if (!section_fits(h, h->pixels_off + gr[i].pixel_offset, bytes, 1) ||
            gr[i].vram_offset + bytes > vram_size ||
            (gr[i].vram_offset & ((1u << h->vram_step_shift) - 1)) != 0)
            return fail("%s has a bad graphic", "the scene");
    }
    const gd_layer_desc *layers = (const gd_layer_desc *)(base + h->layers_off);
    for (int i = 0; i < h->layer_count; i++)
    {
        const gd_layer_desc *l = &layers[i];
        if (l->node >= h->node_count || l->tile_base < 1 || l->tile_base > 7 ||
            l->map_offset % 2 != 0 || l->map_offset > h->total_size - h->maps_off ||
            !section_fits(h, h->maps_off + l->map_offset, (uint32_t)l->width * l->height, 2))
            return fail("%s has a bad tile layer", "the scene");
    }
    if (h->maps_off - h->bg_tiles_off > GD_BG_TILES_MAX)
        return fail("%s has too many tiles", "the scene");
    const gd_camera_desc *cameras = (const gd_camera_desc *)(base + h->cameras_off);
    for (int i = 0; i < h->camera_count; i++)
    {
        if (cameras[i].node >= h->node_count)
            return fail("%s has a bad camera", "the scene");
    }
    const char *message;
    if (!gd__scripts_validate(h, &message))
        return fail("%s", message);
    return true;
}

static void setup_vram(const gd_scene_header *h)
{
    static const SpriteMapping mappings[] = {
        SpriteMapping_1D_32, SpriteMapping_1D_64, SpriteMapping_1D_128, SpriteMapping_1D_256,
    };

    vramSetBankA(VRAM_A_MAIN_SPRITE);
    if (h->vram_banks == 2)
        vramSetBankB(VRAM_B_MAIN_SPRITE_0x06420000);
    else
        vramSetBankB(VRAM_B_LCD);

    // oamInit() ORs the mapping into DISPCNT, so clear the previous scene's.
    REG_DISPCNT &= ~(DISPLAY_SPR_1D | DISPLAY_SPR_1D_SIZE_256);
    // This also hides every sprite from the previous scene.
    oamInit(&oamMain, mappings[h->vram_step_shift - 5], false);
}

#define BG_ACTIVE_MASK                                                                     \
    (DISPLAY_BG0_ACTIVE | DISPLAY_BG1_ACTIVE | DISPLAY_BG2_ACTIVE | DISPLAY_BG3_ACTIVE)

// What gd__backgrounds_commit() writes in the next VBlank. BG numbers go
// to the layers by draw order, so any BG can show any layer's maps.
static struct {
    uint16_t control;
    uint16_t scroll_x, scroll_y;
} backgrounds[GD_MAX_LAYERS];
static int background_count;
static uint8_t map_dirty;       // a bit for each layer whose map changed

bool gd_scene_change(const char *res_path)
{
    char path[160];
    if (!nitro_path(res_path, path, sizeof(path)))
        return fail("%s is not a res:// path", res_path);

    size_t packed_size = 0;
    uint8_t *packed = read_file(path, &packed_size);
    if (packed == NULL)
        return fail("could not read %s", path);

    // BIOS LZ77 header: 0x10, then the unpacked size in 24 bits.
    if (packed[0] != 0x10)
    {
        free(packed);
        return fail("%s is not LZ77-compressed", path);
    }
    size_t size = packed[1] | (packed[2] << 8) | (packed[3] << 16);
    uint8_t *data = malloc((size + 3) & ~3u);
    if (data == NULL)
    {
        free(packed);
        return fail("not enough RAM for %s", path);
    }
    decompress(packed, data, LZ77);
    free(packed);

    const gd_scene_header *h = (const gd_scene_header *)data;
    if (!validate(h, size))
    {
        free(data);
        return false;
    }

    // From here on the new scene replaces the old one.
    gd__scripts_unload();
    free(scene_data);
    scene_data = data;
    header = h;
    sprite_descs = (const gd_sprite_desc *)(data + h->sprites_off);
    frames = (const gd_frame *)(data + h->frames_off);
    graphics = (const gd_graphic *)(data + h->graphics_off);
    layer_descs = (const gd_layer_desc *)(data + h->layers_off);

    setup_vram(h);
    // No backgrounds until the scene has been laid out.
    REG_DISPCNT &= ~BG_ACTIVE_MASK;

    // DMA reads main RAM directly, past the CPU cache, so flush first.
    // Never memcpy into VRAM: it may write single bytes, which VRAM ignores.
    DC_FlushRange(data, size);
    dmaCopy(data + h->palette_off, SPRITE_PALETTE, h->palette_count * 2);
    for (int i = 0; i < h->graphic_count; i++)
    {
        const gd_graphic *g = &graphics[i];
        dmaCopy(data + h->pixels_off + g->pixel_offset,
                (uint8_t *)SPRITE_GFX + g->vram_offset, g->shape_w * g->shape_h);
    }

    // Entry 0 is Godot's clear colour, which shows behind everything.
    dmaCopy(data + h->bg_palette_off, BG_PALETTE, h->bg_palette_count * 2);
    if (h->maps_off > h->bg_tiles_off)
        dmaCopy(data + h->bg_tiles_off, BG_TILE_RAM(GD_BG_TILES_START / 0x4000),
                h->maps_off - h->bg_tiles_off);

    gd__load_nodes(h);
    gd__layers_load(h);
    gd__cameras_load(h);
    gd__order_load(h);
    map_dirty = 0;

    for (int i = 0; i < h->sprite_count; i++)
    {
        sprite_state[i].frame = sprite_descs[i].start_frame;
        sprite_state[i].timer = 0;
        sprite_state[i].playing = sprite_descs[i].flags & GD_SPRITE_PLAYING;
    }

    if (!gd__scripts_load(h))
    {
        // Leave a scene with no nodes rather than one with half its scripts.
        gd__node_count = 0;
        gd__draw_count = 0;
        header = NULL;
        return fail("not enough RAM for the scripts in %s", path);
    }
    gd__scripts_ready();
    return true;
}

// ---------------------------------------------------------------------------
// Sprites

// The affine matrices used this frame. Sprites with the same matrix share one.
static int16_t affine[GD_MAX_AFFINE][4];
static int affine_count;

static inline int16_t clamp16(int64_t v)
{
    return v < -32768 ? -32768 : v > 32767 ? 32767 : (int16_t)v;
}

// The OAM matrix slot for this PA..PD, or -1 if all 32 are taken.
static int affine_slot(int16_t pa, int16_t pb, int16_t pc, int16_t pd)
{
    for (int i = 0; i < affine_count; i++)
    {
        if (affine[i][0] == pa && affine[i][1] == pb && affine[i][2] == pc && affine[i][3] == pd)
            return i;
    }
    if (affine_count == GD_MAX_AFFINE)
        return -1;
    int i = affine_count++;
    affine[i][0] = pa;
    affine[i][1] = pb;
    affine[i][2] = pc;
    affine[i][3] = pd;
    // libnds names them by what they step: hdx = PA, hdy = PC, vdx = PB, vdy = PD.
    oamAffineTransformation(&oamMain, i, pa, pc, pb, pd);
    return i;
}

static void advance(int i)
{
    const gd_sprite_desc *d = &sprite_descs[i];
    gd_sprite_state *st = &sprite_state[i];
    const gd_frame *f = &frames[d->first_frame + st->frame];
    if (!st->playing || f->ticks == 0 || ++st->timer < f->ticks)
        return;

    st->timer = 0;
    if (st->frame + 1 < d->frame_count)
        st->frame++;
    else if (d->flags & GD_SPRITE_LOOPING)
        st->frame = 0;
    else
        st->playing = false;
}

// Put a sprite in an OAM slot, for a screen whose top-left corner is at
// `camera` in the world. False if none of it is on screen.
static bool draw_sprite(int i, int slot, int priority, gd_vector2 camera)
{
    const gd_sprite_desc *d = &sprite_descs[i];
    const gd_node *n = &gd__nodes[d->node];
    const gd_frame *f = &frames[d->first_frame + sprite_state[i].frame];
    const gd_graphic *g = &graphics[f->graphic];
    const void *gfx = (const uint8_t *)SPRITE_GFX + g->vram_offset;
    SpriteSize size = shape_size(g->shape_w, g->shape_h);
    bool flip_h = d->flags & GD_SPRITE_FLIP_H;
    bool flip_v = d->flags & GD_SPRITE_FLIP_V;
    const gd_transform *t = &n->global;
    fx32 o_x = t->o_x - camera.x, o_y = t->o_y - camera.y;

    if (!n->visible_in_tree)
        return false;

    if (is_translation(t))
    {
        int x = fx_round(o_x) + f->dx;
        int y = fx_round(o_y) + f->dy;

        // The hardware flips the whole OAM shape, not just the image, so a
        // padded image would jump sideways. Move the shape back by the padding.
        if (flip_h)
            x -= g->shape_w - g->width;
        if (flip_v)
            y -= g->shape_h - g->height;

        // OAM y is 8 bits and wraps, so hide sprites that are fully off screen.
        if (x <= -g->shape_w || x >= GDDS_SCREEN_WIDTH || y <= -g->shape_h ||
            y >= GDDS_SCREEN_HEIGHT)
            return false;
        oamSet(&oamMain, slot, x, y, priority, 0, size, SpriteColorFormat_256Color, gfx, -1,
               false, false, flip_h, flip_v, false);
        return true;
    }

    // Rotated, scaled or skewed: an affine sprite in a double-size box,
    // centred on the shape's centre. The hardware maps each screen pixel
    // back into the shape with the inverse matrix, so the image can turn
    // without leaving the box. Flip bits do nothing on affine sprites, so
    // the flips go into the matrix instead.
    int sw = g->shape_w, sh = g->shape_h;

    // Where the shape's centre sits, relative to the node.
    fx32 lx = (fx32)(flip_h ? f->dx + g->width - sw / 2 : f->dx + sw / 2) << FX_SHIFT;
    fx32 ly = (fx32)(flip_v ? f->dy + g->height - sh / 2 : f->dy + sh / 2) << FX_SHIFT;
    fx32 cx = fx_mul(t->x_x, lx) + fx_mul(t->y_x, ly) + o_x;
    fx32 cy = fx_mul(t->x_y, lx) + fx_mul(t->y_y, ly) + o_y;

    // The linear part, with the flips folded in, then its inverse in 8.8.
    fx32 ax = flip_h ? -t->x_x : t->x_x, ay = flip_h ? -t->x_y : t->x_y;
    fx32 bx = flip_v ? -t->y_x : t->y_x, by = flip_v ? -t->y_y : t->y_y;
    int64_t det = ((int64_t)ax * by - (int64_t)bx * ay) >> FX_SHIFT;
    if (det == 0)
        return false;
    int16_t pa = clamp16((int64_t)by * 256 / det);
    int16_t pb = clamp16(-(int64_t)bx * 256 / det);
    int16_t pc = clamp16(-(int64_t)ay * 256 / det);
    int16_t pd = clamp16((int64_t)ax * 256 / det);

    // Godot samples each screen pixel at its centre; the DS samples at its
    // top-left corner, measured from a box centre on whole pixels. So the
    // ideal box centre is half a pixel up and left of the shape's centre,
    // and of the whole-pixel centres around it, pick the one whose error,
    // mapped into the image, is smallest. Ties go to the side the DS's
    // rounding down forgives, which keeps mirrored and quarter-turned
    // sprites on exactly the pixels Godot draws.
    fx32 ideal_x = cx - FX_ONE / 2, ideal_y = cy - FX_ONE / 2;
    int x = 0, y = 0;
    int32_t best = INT32_MAX;
    for (int i = 0; i < 4; i++)
    {
        int bx_ = (ideal_x >> FX_SHIFT) + (i & 1);
        int by_ = (ideal_y >> FX_SHIFT) + (i >> 1);
        fx32 ex = (int32_t)(bx_ << FX_SHIFT) - ideal_x;
        fx32 ey = (int32_t)(by_ << FX_SHIFT) - ideal_y;
        int32_t tx = ((pa * ex + pb * ey) >> 8) - FX_ONE / 100;
        int32_t ty = ((pc * ex + pd * ey) >> 8) - FX_ONE / 100;
        int32_t cost = abs(tx) > abs(ty) ? abs(tx) : abs(ty);
        if (cost < best)
        {
            best = cost;
            x = bx_ - sw;
            y = by_ - sh;
        }
    }

    if (x <= -2 * sw || x >= GDDS_SCREEN_WIDTH || y <= -2 * sh || y >= GDDS_SCREEN_HEIGHT)
        return false;
    // Only sprites on screen take one of the 32 matrices.
    int matrix = affine_slot(pa, pb, pc, pd);
    if (matrix < 0)
        return false;
    oamSet(&oamMain, slot, x, y, priority, 0, size, SpriteColorFormat_256Color, gfx, matrix,
           true, false, false, false, false);
    return true;
}

static void draw_layer(int i, gd_priorities *priorities, gd_vector2 camera)
{
    const gd_layer_desc *d = &layer_descs[i];
    const gd_node *n = &gd__nodes[d->node];
    if (!n->visible_in_tree)
        return;

    int x = fx_round(n->global.o_x - camera.x);
    int y = fx_round(n->global.o_y - camera.y);
    if (gd__layer_stream(i, x, y))
        map_dirty |= 1 << i;

    int bg = priorities->layers;
    int priority = gd__layer_priority(priorities);
    // Each 64x32 map takes two of the 2 KB map slots.
    backgrounds[bg].control = BG_64x32 | BG_MAP_BASE(i * 2) | BG_TILE_BASE(d->tile_base) |
                              BG_PRIORITY(priority) |
                              ((d->flags & GD_LAYER_256_COLORS) ? BG_COLOR_256 : BG_COLOR_16);
    backgrounds[bg].scroll_x = -x & 511;
    backgrounds[bg].scroll_y = -y & 255;
}

void gd__backgrounds_commit(void)
{
    for (int i = 0; i < GD_MAX_LAYERS; i++)
    {
        if (!(map_dirty & (1 << i)))
            continue;
        DC_FlushRange(gd__screen_maps[i], sizeof(gd__screen_maps[i]));
        dmaCopy(gd__screen_maps[i], BG_MAP_RAM(i * 2), sizeof(gd__screen_maps[i]));
    }
    map_dirty = 0;

    for (int bg = 0; bg < background_count; bg++)
    {
        BGCTRL[bg] = backgrounds[bg].control;
        BG_OFFSET[bg].x = backgrounds[bg].scroll_x;
        BG_OFFSET[bg].y = backgrounds[bg].scroll_y;
    }
    // BG0 to BG3's bits are next to each other.
    REG_DISPCNT = (REG_DISPCNT & ~BG_ACTIVE_MASK) |
                  (((1 << background_count) - 1) * DISPLAY_BG0_ACTIVE);
}

void gd_scene_update(void)
{
    if (header == NULL)
        return;

    gd__update_globals();
    gd__camera_update();
    gd_vector2 camera = gd__camera_origin();
    affine_count = 0;

    for (int i = 0; i < header->sprite_count; i++)
        advance(i);

    // Front to back: the DS draws lower OAM slots and BG numbers on top.
    gd__order_sort();
    gd_priorities priorities = { 0 };
    int slot = 0;
    for (int i = 0; i < gd__draw_count; i++)
    {
        const gd_draw_item *item = &gd__draw_items[i];
        if (item->is_layer)
        {
            draw_layer(item->index, &priorities, camera);
            continue;
        }
        // Sprites off screen must not use up a priority.
        gd_priorities next = priorities;
        int priority = gd__sprite_priority(&next);
        if (draw_sprite(item->index, slot, priority, camera))
        {
            priorities = next;
            slot++;
        }
    }
    background_count = priorities.layers;

    // Hide the slots the last frame used and this one does not.
    static int used_slots;
    for (int i = slot; i < used_slots; i++)
        oamClearSprite(&oamMain, i);
    used_slots = slot;
}
