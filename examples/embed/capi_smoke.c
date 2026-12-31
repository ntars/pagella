/* C smoke test for the pagella C ABI (MB-06). */
#include <stdio.h>
#include <string.h>
#include "pagella.h"

int main(int argc, char **argv) {
    char err[256] = {0};
    if (argc < 3) {
        fprintf(stderr, "usage: %s <pdf> <out.png>\n", argv[0]);
        return 2;
    }
    printf("version=%s\n", pagella_version());

    char *text = pagella_text(argv[1], err, sizeof(err));
    if (text == NULL) {
        fprintf(stderr, "text failed: %s\n", err);
        return 1;
    }
    printf("text_len=%zu\n", strlen(text));
    pagella_free(text);

    if (pagella_render(argv[1], 1, 72.0, argv[2], err, sizeof(err)) != 0) {
        fprintf(stderr, "render failed: %s\n", err);
        return 1;
    }
    printf("render_ok\n");

    char *bad = pagella_text("/nonexistent-pagella-input.pdf", err, sizeof(err));
    if (bad != NULL) {
        fprintf(stderr, "expected an error for a missing file\n");
        pagella_free(bad);
        return 1;
    }
    printf("error=%s\n", err);
    return 0;
}
