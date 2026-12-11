/* Test-only adapter. Build against upstream fast-lzma2; never part of the app. */
#include <stdio.h>
#include <stdlib.h>
#include "fast-lzma2.h"
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
int main(int argc,char **argv) {
    if(argc!=3)return 2;
#ifdef _WIN32
    _setmode(_fileno(stdout),_O_BINARY);
#endif
    FILE *f=fopen(argv[1],"rb");if(!f)return 3;
    fseek(f,0,SEEK_END);size_t n=ftell(f);rewind(f);
    unsigned char *input=malloc(n+1);
    /* Raw LZMA2 gets a 128 MiB property byte for FL2's stand-alone decoder. */
    input[0]=30;fread(input+1,1,n,f);fclose(f);
    size_t expected=(size_t)strtoull(argv[2],NULL,10);
    unsigned char *out=malloc(expected+1);
    size_t result=FL2_decompress(out,expected+1,input,n+1);
    if(FL2_isError(result)){fprintf(stderr,"%s\n",FL2_getErrorName(result));return 4;}
    if(result!=expected)return 5;
    fwrite(out,1,result,stdout);free(out);free(input);return 0;
}
