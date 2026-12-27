#ifndef __APPLE__
#define _GNU_SOURCE
#endif
#include <dlfcn.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

#ifdef __APPLE__
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>
#define OUT(type) struct type *
#define DIRECTORY DIR *
#define FILE_HANDLE FILE *
#define HOOK(ret, name, args, call)                                            \
  static ret my_##name args {                                                  \
    seen(path);                                                                \
    return name call;                                                          \
  }                                                                            \
  __attribute__((used, section("__DATA,__interpose"))) static const struct {   \
    const void *mine, *theirs;                                                 \
  } pair_##name = {(const void *)my_##name, (const void *)name};
#define PLAIN(name) name
#else
#define OUT(type) void *
#define DIRECTORY void *
#define FILE_HANDLE void *
typedef long ssize_t;
ssize_t write(int, const void *, size_t);
int close(int);
#define PLAIN(name) ((int (*)(const char *, int, ...))dlsym(RTLD_NEXT, #name))
#define HOOK(ret, name, args, call)                                            \
  ret name args {                                                              \
    ret(*real) args = (ret(*) args)dlsym(RTLD_NEXT, #name);                    \
    seen(path);                                                                \
    return real call;                                                          \
  }
#endif

static void seen(const char *path) {
  const char *log = getenv("LUMIT_TOUCHED");
  char line[4100];
  size_t size;
  int file;
  if (!path || !log || !strstr(path, "guarded") || strlen(path) > 4096)
    return;
#ifdef __APPLE__
  file = open(log, O_WRONLY | O_APPEND | O_CREAT, 0600);
#else
  file = PLAIN(open)(log, 02101, 0600);
#endif
  if (file < 0)
    return;
  size = strlen(path);
  memcpy(line, path, size);
  line[size] = '\n';
  if (write(file, line, size + 1) < 0)
    abort();
  close(file);
}

#define MODE                                                                   \
  va_list rest;                                                                \
  va_start(rest, flags);                                                       \
  int mode = va_arg(rest, int);                                                \
  va_end(rest);                                                                \
  seen(path);

#ifdef __APPLE__
static int my_open(const char *path, int flags, ...) {
  MODE return open(path, flags, mode);
}
static int my_openat(int dir, const char *path, int flags, ...) {
  MODE return openat(dir, path, flags, mode);
}
__attribute__((used, section("__DATA,__interpose"))) static const struct {
  const void *mine, *theirs;
} pair_open[] = {{(const void *)my_open, (const void *)open},
                 {(const void *)my_openat, (const void *)openat}};
#else
#define OPEN(name)                                                             \
  int name(const char *path, int flags, ...) {                                 \
    MODE return PLAIN(name)(path, flags, mode);                                \
  }
#define OPENAT(name)                                                           \
  int name(int dir, const char *path, int flags, ...) {                        \
    MODE return ((int (*)(int, const char *, int, ...))dlsym(                  \
        RTLD_NEXT, #name))(dir, path, flags, mode);                            \
  }
OPEN(open)
OPEN(open64)
OPENAT(openat)
OPENAT(openat64)
HOOK(int, stat64, (const char *path, void *out), (path, out))
HOOK(int, lstat64, (const char *path, void *out), (path, out))
HOOK(int, fstatat64, (int dir, const char *path, void *out, int flags),
     (dir, path, out, flags))
HOOK(int, statx,
     (int dir, const char *path, int flags, unsigned mask, void *out),
     (dir, path, flags, mask, out))
HOOK(FILE_HANDLE, fopen64, (const char *path, const char *mode), (path, mode))
#endif

HOOK(int, stat, (const char *path, OUT(stat) out), (path, out))
HOOK(int, lstat, (const char *path, OUT(stat) out), (path, out))
HOOK(int, fstatat, (int dir, const char *path, OUT(stat) out, int flags),
     (dir, path, out, flags))
HOOK(int, access, (const char *path, int mode), (path, mode))
HOOK(FILE_HANDLE, fopen, (const char *path, const char *mode), (path, mode))
HOOK(DIRECTORY, opendir, (const char *path), (path))
HOOK(char *, realpath, (const char *path, char *out), (path, out))
HOOK(ssize_t, readlink, (const char *path, char *out, size_t size),
     (path, out, size))
