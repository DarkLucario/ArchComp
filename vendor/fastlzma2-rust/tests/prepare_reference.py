"""Build a differential-test C source from the pinned, unmodified upstream functions.

Usage: python prepare_reference.py /path/to/fast-lzma2 /path/to/reference.c
Compile reference.c together with upstream range_enc.c. C is TEST ONLY;
it is never linked into the Rust crate or Android app.
"""
from pathlib import Path
import sys

upstream, output = map(Path, sys.argv[1:])
text = (upstream / 'radix_engine.h').read_text()

def function(name):
    # Find the named function directly; the preceding declaration may have comments.
    start = text.rfind('static ', 0, text.index(name))
    brace = text.index('{', text.index(name))
    balance = 1
    end = brace + 1
    while balance:
        balance += (text[end] == '{') - (text[end] == '}')
        end += 1
    return text[start:end]

prefix = r'''
/* TEST ONLY: upstream reference functions, BSD-3-Clause, Conor McCarthy. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <stddef.h>
#include <assert.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
#include "range_enc.h"
#define RADIX_NULL_LINK 0xffffffffU
#define RADIX8_TABLE_SIZE 256
#define STACK_SIZE (65536*3)
#define ATOMIC_INITIAL_VALUE -1
typedef struct {U32 head,count;} Head;
typedef struct {U32 prev_index,list_count;} Tail;
typedef struct {U32 *links,*lengths; Head *stack; Head *list_heads; Tail tails_8[256]; U32 end_index; int st_index;} Table;
typedef Table FL2_matchTable;
typedef Table RMF_builder;
#define SetMatchLinkAndLength(pos,link,len) do {tbl->links[pos]=(U32)(link);tbl->lengths[pos]=(U32)(len);}while(0)
#define GetMatchLink(pos) (tbl->links[pos])
#define GetMatchLength(pos) (tbl->lengths[pos])
#define SetNull(pos) (tbl->links[pos]=RADIX_NULL_LINK)
'''
suffix = r'''
int main(int argc,char **argv) {
    if(argc<3)return 2;
#ifdef _WIN32
    _setmode(_fileno(stdout),_O_BINARY);
#endif
    FILE *file=fopen(argv[2],"rb"); if(!file)return 3;
    fseek(file,0,SEEK_END); size_t n=ftell(file);rewind(file);
    BYTE *data=(BYTE*)calloc(n+1,1);fread(data,1,n,file);fclose(file);
    if(!strcmp(argv[1],"radix")) {
        Table table={0}; Table *tbl=&table;
        tbl->links=(U32*)calloc(n+1,4);tbl->lengths=(U32*)calloc(n+1,4);
        tbl->list_heads=(Head*)malloc(65536*sizeof(Head));
        tbl->stack=(Head*)calloc(STACK_SIZE,sizeof(Head));
        memset(tbl->list_heads,0xff,65536*sizeof(Head));
        memset(tbl->tails_8,0xff,sizeof(tbl->tails_8));
        /* InitReference's stack is a U32 list; a separate adapter below preserves it. */
        for(size_t i=0;i+1<n;++i) {
            size_t key=((size_t)data[i]<<8)|data[i+1];
            U32 prev=tbl->list_heads[key].head;
            if(prev!=RADIX_NULL_LINK) {
                SetMatchLinkAndLength(i,prev,2);++tbl->list_heads[key].count;
            } else {SetNull(i);tbl->list_heads[key].count=1;}
            tbl->list_heads[key].head=(U32)i;
        }
        if(n)SetNull(n-1);
        unsigned depth=(unsigned)atoi(argv[3]);
        for(size_t i=0;i<65536;++i) {
            Head h=tbl->list_heads[i];
            if(h.head!=RADIX_NULL_LINK && h.count>1)
                RMF_recurseListsReference(tbl,data,n,h.head,h.count,depth);
        }
        for(size_t i=0;i<n;++i) {
            U32 pair[2]={0,0};
            if(tbl->links[i]!=RADIX_NULL_LINK) {pair[0]=(U32)i-tbl->links[i];pair[1]=tbl->lengths[i];}
            fwrite(pair,4,2,stdout);
        }
        free(tbl->links);free(tbl->lengths);free(tbl->stack);free(tbl->list_heads);
    } else {
        BYTE *out=(BYTE*)malloc(n*8+1024);LZMA2_prob probs[256];RC_encoder rc;
        for(unsigned i=0;i<256;++i)probs[i]=1024;
        RC_reset(&rc);RC_setOutputBuffer(&rc,out);
        for(size_t i=0;i<n;++i) {
            RC_encodeBit(&rc,&probs[i%127+1],data[i]&1);
            RC_encodeBitTree(&rc,probs,8,data[i]);
            RC_encodeBitTreeReverse(&rc,probs,8,data[i]);
            RC_encodeDirect(&rc,data[i],8);
        }
        RC_flush(&rc);fwrite(out,1,rc.out_index,stdout);free(out);
    }
    free(data);return 0;
}
'''
output.write_text(prefix + function('RMF_recurseListsReference') + suffix)
