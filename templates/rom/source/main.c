// SPDX-License-Identifier: MIT
//
// The game loop. gd2nds packs the project's scenes into NitroFS, names
// the main scene in gd2nds_project.h, and compiles the scripts into
// scripts/. Each frame runs the scripts, then draws the scene.

#include <stdio.h>

#include <filesystem.h>
#include <nds.h>

#include "gdds/gdds.h"
#include "gdds/script.h"
#include "gd2nds_project.h"

#ifdef GD2NDS_MAIN_SCENE
static void halt(void)
{
    while (1)
        swiWaitForVBlank();
}
#endif

int main(int argc, char **argv)
{
    (void)argc;
    (void)argv;

    gdds_init();
    printf("gd2nds %s\n\n", GD2NDS_VERSION);
    printf("Project: %s\n", GD2NDS_PROJECT_NAME);

#ifdef GD2NDS_MAIN_SCENE
    if (!nitroFSInit(NULL))
    {
        printf("\nerror: could not open NitroFS.\n"
               "Run the .nds in an emulator or a\n"
               "flashcart that supports it.\n");
        halt();
    }
    if (!gd_scene_change(GD2NDS_MAIN_SCENE))
    {
        printf("\nerror: %s\n", gd_scene_error());
        halt();
    }
#else
    printf("\nThe project has no main scene.\n");
#endif

    while (1)
    {
        gdds_frame_begin();
        gd_scene_process();
        gd_scene_update();
        gdds_frame_end();
    }

    return 0;
}
