/* N-API binding for the pagella C ABI (MB-06). */
#include <node_api.h>
#include <stdlib.h>
#include <string.h>
#include "pagella.h"

static int copy_string(napi_env env, napi_value value, char *out, size_t len) {
  size_t copied = 0;
  if (napi_get_value_string_utf8(env, value, out, len, &copied) != napi_ok) {
    return 0;
  }
  return 1;
}

static napi_value throw_error(napi_env env, const char *message) {
  napi_throw_error(env, NULL, message);
  return NULL;
}

static napi_value version_fn(napi_env env, napi_callback_info info) {
  (void)info;
  napi_value out;
  napi_create_string_utf8(env, pagella_version(), NAPI_AUTO_LENGTH, &out);
  return out;
}

static napi_value text_fn(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value args[1];
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  if (argc < 1) return throw_error(env, "text(path) requires a path");
  char path[4096];
  if (!copy_string(env, args[0], path, sizeof(path))) {
    return throw_error(env, "path must be a string");
  }
  char err[256] = {0};
  char *result = pagella_text(path, err, sizeof(err));
  if (result == NULL) return throw_error(env, err);
  napi_value out;
  napi_create_string_utf8(env, result, NAPI_AUTO_LENGTH, &out);
  pagella_free(result);
  return out;
}

static napi_value render_fn(napi_env env, napi_callback_info info) {
  size_t argc = 4;
  napi_value args[4];
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  if (argc < 4) return throw_error(env, "render(pdf, page, dpi, outPng) requires 4 arguments");
  char path[4096], out_png[4096];
  if (!copy_string(env, args[0], path, sizeof(path)) ||
      !copy_string(env, args[3], out_png, sizeof(out_png))) {
    return throw_error(env, "path arguments must be strings");
  }
  int32_t page = 1;
  double dpi = 72.0;
  napi_get_value_int32(env, args[1], &page);
  napi_get_value_double(env, args[2], &dpi);
  char err[256] = {0};
  if (pagella_render(path, (uint32_t)(page < 1 ? 1 : page), dpi, out_png, err, sizeof(err)) != 0) {
    return throw_error(env, err);
  }
  napi_value undef;
  napi_get_undefined(env, &undef);
  return undef;
}

static napi_value convert_fn(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value args[3];
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  if (argc < 2) return throw_error(env, "convert(input, output, fmt) requires at least 2 arguments");
  char input[4096], output[4096], fmt[16] = "pdf";
  if (!copy_string(env, args[0], input, sizeof(input)) ||
      !copy_string(env, args[1], output, sizeof(output))) {
    return throw_error(env, "path arguments must be strings");
  }
  if (argc >= 3) copy_string(env, args[2], fmt, sizeof(fmt));
  char err[256] = {0};
  if (pagella_convert(input, output, fmt, err, sizeof(err)) != 0) {
    return throw_error(env, err);
  }
  napi_value undef;
  napi_get_undefined(env, &undef);
  return undef;
}

static napi_value init(napi_env env, napi_value exports) {
  napi_value fn;
  napi_create_function(env, "version", NAPI_AUTO_LENGTH, version_fn, NULL, &fn);
  napi_set_named_property(env, exports, "version", fn);
  napi_create_function(env, "text", NAPI_AUTO_LENGTH, text_fn, NULL, &fn);
  napi_set_named_property(env, exports, "text", fn);
  napi_create_function(env, "render", NAPI_AUTO_LENGTH, render_fn, NULL, &fn);
  napi_set_named_property(env, exports, "render", fn);
  napi_create_function(env, "convert", NAPI_AUTO_LENGTH, convert_fn, NULL, &fn);
  napi_set_named_property(env, exports, "convert", fn);
  return exports;
}

NAPI_MODULE(NODE_GYP_MODULE_NAME, init)
