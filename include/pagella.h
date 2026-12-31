/* Pagella C ABI (MB-06). */
#ifndef PAGELLA_H
#define PAGELLA_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Version string (static, do not free). */
const char *pagella_version(void);

/* Extract text from a PDF; returns a string to free with pagella_free(),
   or NULL on error (NUL-terminated message written to err_buf). */
char *pagella_text(const char *pdf_path, char *err_buf, size_t err_len);

/* Render one PDF page (1-based) to PNG. Returns 0 on success, -1 on error. */
int pagella_render(const char *pdf_path, uint32_t page, double dpi,
                   const char *out_png, char *err_buf, size_t err_len);

/* Convert a document to fmt ("pdf", currently DOCX -> PDF only).
   Returns 0 on success, -1 on error. */
int pagella_convert(const char *input, const char *output, const char *fmt,
                    char *err_buf, size_t err_len);

/* Free a string returned by pagella_text() (NULL is a no-op). */
void pagella_free(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* PAGELLA_H */
