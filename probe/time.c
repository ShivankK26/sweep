#include <sys/attr.h>
#include <fcntl.h>
#include <unistd.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#define N 8192
static attrgroup_t ext, common, filea; static long files;
static void walk(int parent, const char *name) {
  int fd = openat(parent, name, O_RDONLY|O_DIRECTORY|O_NOFOLLOW); if (fd < 0) return; static int d; if (d >= 31) { close(fd); return; } d++;
  struct attrlist al = {.bitmapcount=5, .commonattr=ATTR_CMN_RETURNED_ATTRS|ATTR_CMN_NAME|ATTR_CMN_ERROR|ATTR_CMN_OBJTYPE|common, .dirattr=ATTR_DIR_MOUNTSTATUS, .fileattr=filea, .forkattr=ext};
  static __thread char bufs[32][1<<17]; static int depth; char *buf = bufs[depth++]; int n;
  static char names[32][N][64]; int k = 0; char (*nm)[64] = names[depth-1];
  while ((n = getattrlistbulk(fd, &al, buf, 1<<17, FSOPT_ATTR_CMN_EXTENDED)) > 0) {
    char *p = buf;
    for (int i = 0; i < n; i++) { uint32_t l, t; memcpy(&l,p,4); attribute_set_t r; memcpy(&r,p+4,20); char *q = p+24; if (r.commonattr & ATTR_CMN_ERROR) q += 4;
      attrreference_t a; memcpy(&a,q,8); memcpy(&t,q+8+((r.commonattr & ATTR_CMN_DEVID)?4:0),4); files++;
      if (t == 2 && k < N) strlcpy(nm[k++], q + a.attr_dataoffset, 64); p += l; }
  }
  if (n < 0) perror("bulk");
  for (int i = 0; i < k; i++) walk(fd, nm[i]);
  close(fd); depth--; d--;
}
int main(int c, char **v) {
  attrgroup_t base = ATTR_CMN_DEVID|ATTR_CMN_MODTIME|ATTR_CMN_CHGTIME|ATTR_CMN_ACCESSMASK|ATTR_CMN_FLAGS|ATTR_CMN_FILEID, f = ATTR_FILE_LINKCOUNT|ATTR_FILE_ALLOCSIZE|ATTR_FILE_DATALENGTH;
  struct { const char *n; attrgroup_t c, f, e; } m[] = {
    {"names only",0,0,0}, {"+stat",base,f,0}, {"+flags",base,f,ATTR_CMNEXT_EXT_FLAGS}, {"+flags+id",base,f,ATTR_CMNEXT_EXT_FLAGS|ATTR_CMNEXT_CLONEID},
    {"+flags+id+refcnt",base,f,ATTR_CMNEXT_EXT_FLAGS|ATTR_CMNEXT_CLONEID|0x1000}, {"+flags+private",base,f,ATTR_CMNEXT_EXT_FLAGS|ATTR_CMNEXT_PRIVATESIZE}, {"all",base,f,ATTR_CMNEXT_EXT_FLAGS|ATTR_CMNEXT_CLONEID|0x1000|ATTR_CMNEXT_PRIVATESIZE}};
  for (int round = 0; round < 3; round++) for (int i = 0; i < 7; i++) {
    common = m[i].c; filea = m[i].f; ext = m[i].e; files = 0; struct timespec a, b; clock_gettime(CLOCK_MONOTONIC,&a); walk(AT_FDCWD, v[1]); clock_gettime(CLOCK_MONOTONIC,&b);
    printf("%d %-18s %ld entries %.1f ms\n", round, m[i].n, files, (b.tv_sec-a.tv_sec)*1e3+(b.tv_nsec-a.tv_nsec)/1e6);
  }
}
