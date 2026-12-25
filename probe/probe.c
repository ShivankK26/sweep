#include <sys/attr.h>
#include <sys/stat.h>
#include <sys/vnode.h>
#include <fcntl.h>
#include <unistd.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
#ifndef ATTR_CMNEXT_CLONE_REFCNT
#define ATTR_CMNEXT_CLONE_REFCNT 0x1000
#endif
static void dump(char *p, const char *dir) {
  uint32_t len; memcpy(&len, p, 4); p += 4;
  attribute_set_t r; memcpy(&r, p, sizeof r); p += sizeof r;
  uint32_t err = 0; if (r.commonattr & ATTR_CMN_ERROR) { memcpy(&err, p, 4); p += 4; }
  char *name = "?"; if (r.commonattr & ATTR_CMN_NAME) { attrreference_t a; memcpy(&a, p, 8); name = p + a.attr_dataoffset; p += 8; }
  uint32_t dev=0,type=0; uint64_t ino=0;
  if (r.commonattr & ATTR_CMN_DEVID) { memcpy(&dev,p,4); p+=4; }
  if (r.commonattr & ATTR_CMN_OBJTYPE) { memcpy(&type,p,4); p+=4; }
  if (r.commonattr & ATTR_CMN_FILEID) { memcpy(&ino,p,8); p+=8; }
  uint32_t nl=0; uint64_t al=0, dl=0, pv=0, cid=0, fl=0; uint32_t rc=0;
  if (r.dirattr & ATTR_DIR_ALLOCSIZE) { memcpy(&al,p,8); p+=8; }
  if (r.dirattr & ATTR_DIR_DATALENGTH) { memcpy(&dl,p,8); p+=8; }
  if (r.fileattr & ATTR_FILE_LINKCOUNT) { memcpy(&nl,p,4); p+=4; }
  if (r.fileattr & ATTR_FILE_ALLOCSIZE) { memcpy(&al,p,8); p+=8; }
  if (r.fileattr & ATTR_FILE_DATALENGTH) { memcpy(&dl,p,8); p+=8; }
  if (r.forkattr & ATTR_CMNEXT_PRIVATESIZE) { memcpy(&pv,p,8); p+=8; }
  if (r.forkattr & ATTR_CMNEXT_CLONEID) { memcpy(&cid,p,8); p+=8; }
  if (r.forkattr & ATTR_CMNEXT_EXT_FLAGS) { memcpy(&fl,p,8); p+=8; }
  if (r.forkattr & ATTR_CMNEXT_CLONE_REFCNT) { memcpy(&rc,p,4); p+=4; }
  char full[2048]; snprintf(full, sizeof full, "%s/%s", dir, name); struct stat st = {0}; lstat(full, &st);
  printf("%-14s ret %08x/%x/%x/%x err %u t%u dev %d ino %d nlink %u alloc %llu/%llu len %llu/%lld priv %llu clone %llu flags %llx refcnt %u\n",
    name, r.commonattr, r.dirattr, r.fileattr, r.forkattr, err, type, dev==(uint32_t)st.st_dev, ino==st.st_ino, nl,
    al, (unsigned long long)st.st_blocks*512, dl, (long long)st.st_size, pv, cid, fl, rc);
}
int main(int c, char **v) {
  struct attrlist al = {0}; al.bitmapcount = 5;
  al.commonattr = ATTR_CMN_RETURNED_ATTRS|ATTR_CMN_NAME|ATTR_CMN_ERROR|ATTR_CMN_DEVID|ATTR_CMN_OBJTYPE|ATTR_CMN_FILEID;
  al.dirattr = ATTR_DIR_ALLOCSIZE|ATTR_DIR_DATALENGTH;
  al.fileattr = ATTR_FILE_LINKCOUNT|ATTR_FILE_ALLOCSIZE|ATTR_FILE_DATALENGTH;
  al.forkattr = ATTR_CMNEXT_PRIVATESIZE|ATTR_CMNEXT_CLONEID|ATTR_CMNEXT_EXT_FLAGS|ATTR_CMNEXT_CLONE_REFCNT;
  int fd = open(v[1], O_RDONLY|O_DIRECTORY); static char buf[1<<17]; int n;
  while ((n = getattrlistbulk(fd, &al, buf, sizeof buf, FSOPT_ATTR_CMN_EXTENDED)) > 0) {
    char *p = buf; for (int i = 0; i < n; i++) { uint32_t l; memcpy(&l, p, 4); dump(p, v[1]); p += l; }
  }
  if (n < 0) perror("bulk");
}
