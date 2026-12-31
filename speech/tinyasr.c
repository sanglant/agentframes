/* Speech to words with TinyASR, for `agentframes transcribe`. A program of its own, because TinyASR is under the GPL.
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Usage: agentframes-tinyasr <model.tzf> <silero_vad.onnx> <language> <threads>
 * In: mono 32-bit floats at 16 kHz. Out: one JSON list of {"text", "start", "end"} per line, in seconds. */
#include <stdio.h>
#include <stdlib.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

#include "tinyasr.h"

static void drain(tinyasr_file *file) {
    const char *words;
    while ((words = tinyasr_file_next(file)) != NULL) puts(words);
}

int main(int argc, char **argv) {
    static float sound[16000];
    char error[512] = "";
    if (argc != 5) {
        fprintf(stderr, "usage: %s <model.tzf> <silero_vad.onnx> <language> <threads>\n", argv[0]);
        return 2;
    }
    tinyasr_models *models = tinyasr_load_file(argv[1], argv[2], error, sizeof error);
    if (models == NULL) {
        fprintf(stderr, "%s\n", error);
        return 1;
    }
    tinyasr_set_threads(models, (uint32_t)atoi(argv[4]));
    tinyasr_file *file = tinyasr_file_new(models, argv[3], 0, error, sizeof error);
    if (file == NULL) {
        fprintf(stderr, "%s\n", error);
        tinyasr_free(models);
        return 1;
    }
#ifdef _WIN32
    /* Or it would end at the first byte 26 and leave out some of value 13. */
    _setmode(_fileno(stdin), _O_BINARY);
#endif
    size_t n;
    while ((n = fread(sound, sizeof *sound, sizeof sound / sizeof *sound, stdin)) > 0) {
        tinyasr_file_push(file, sound, n);
        drain(file);
    }
    tinyasr_file_finish(file);
    drain(file);
    tinyasr_file_free(file);
    tinyasr_free(models);
    return ferror(stdin) || fflush(stdout) != 0;
}
