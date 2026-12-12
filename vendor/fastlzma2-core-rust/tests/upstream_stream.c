/* Test-only adapter for the pinned upstream C encoder. */
#include <stdio.h>
#include <stdlib.h>
#include "fast-lzma2.h"
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
static void checked(size_t value){if(FL2_isError(value)){fprintf(stderr,"%s\n",FL2_getErrorName(value));exit(4);}}
int main(int argc,char **argv) {
    if(argc!=5)return 2;
#ifdef _WIN32
    _setmode(_fileno(stdout),_O_BINARY);
#endif
    FILE *file=fopen(argv[1],"rb");if(!file)return 3;
    fseek(file,0,SEEK_END);size_t n=ftell(file);rewind(file);
    unsigned char *input=malloc(n+1);fread(input,1,n,file);fclose(file);
    FL2_CStream *stream=FL2_createCStreamMt(atoi(argv[3]),0);if(!stream)return 5;
    checked(FL2_CStream_setParameter(stream,FL2_p_compressionLevel,atoi(argv[2])));
    checked(FL2_CStream_setParameter(stream,FL2_p_dictionarySize,strtoul(argv[4],NULL,10)));
    checked(FL2_CStream_setParameter(stream,FL2_p_omitProperties,1));
    checked(FL2_initCStream(stream,0));
    unsigned char buffer[65536];FL2_inBuffer in={input,n,0};
    while(in.pos<in.size){
        FL2_outBuffer out={buffer,sizeof(buffer),0};
        checked(FL2_compressStream(stream,&out,&in));fwrite(buffer,1,out.pos,stdout);
    }
    size_t more;
    do {FL2_outBuffer out={buffer,sizeof(buffer),0};more=FL2_endStream(stream,&out);checked(more);fwrite(buffer,1,out.pos,stdout);}while(more);
    FL2_freeCStream(stream);free(input);return 0;
}
