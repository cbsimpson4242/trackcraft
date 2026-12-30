#define _GNU_SOURCE
#include <math.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <dlfcn.h>
#include <stdio.h>
static uint32_t W(float x){uint32_t u;memcpy(&u,&x,4);return u;} static float F(uint32_t u){float x;memcpy(&x,&u,4);return x;}
static float old_log1pf(float x){ // the classic single-precision algorithm, used by libraries before the correctly rounded one
 const float ln2_hi=6.9313812256e-01f,ln2_lo=9.0580006145e-06f,Lp1=6.6666668653e-01f,Lp2=4.0000000596e-01f,Lp3=2.8571429849e-01f,Lp4=2.2222198546e-01f,Lp5=1.8183572590e-01f,Lp6=1.5313838422e-01f,Lp7=1.4798198640e-01f;
 float hfsq,f=0,c=0,s,z,R,u;int32_t k=1,hx=(int32_t)W(x),hu=0,ax=hx&0x7fffffff;
 if(hx<0x3ed413d7){ if(ax<0x31000000){ if(ax<0x24800000)return x; return x-x*x*0.5f;} if(hx>0||hx<=(int32_t)0xbe95f61f){k=0;f=x;hu=1;} }
 if(hx>=0x7f800000)return x+x;
 if(k!=0){ if(hx<0x5a000000){u=1.0f+x;hu=(int32_t)W(u);k=(hu>>23)-127;c=(k>0)?1.0f-(u-x):x-(u-1.0f);c/=u;}else{u=x;hu=(int32_t)W(u);k=(hu>>23)-127;c=0;}
  hu&=0x007fffff; if(hu<0x3504f7){u=F(hu|0x3f800000);}else{k+=1;u=F(hu|0x3f000000);hu=(0x00800000-hu)>>2;} f=u-1.0f; }
 hfsq=0.5f*f*f;
 if(hu==0){ if(f==0){ if(k==0)return 0; c+=k*ln2_lo; return k*ln2_hi+c;} R=hfsq*(1.0f-0.66666666666666666f*f); if(k==0)return f-R; return k*ln2_hi-((R-(k*ln2_lo+c))-f);}
 s=f/(2.0f+f);z=s*s;R=z*(Lp1+z*(Lp2+z*(Lp3+z*(Lp4+z*(Lp5+z*(Lp6+z*Lp7))))));
 if(k==0)return f-(hfsq-s*(hfsq+R)); return k*ln2_hi-((hfsq-(s*(hfsq+R)+(k*ln2_lo+c)))-f);}
static int mode=-1; static __thread float ix; static unsigned long n1,n2;
static int M(void){ if(mode<0){char*e=getenv("SHIM");mode=e?atoi(e):0;} return mode;}
static float (*real)(float),(*realh)(float,float);
static void init(void){ if(!real){real=dlsym(RTLD_NEXT,"log1pf");realh=dlsym(RTLD_NEXT,"hypotf");} }
static __thread float cand[8]; static __thread int nc;
static __attribute__((noinline)) void look(char*sp,float b){nc=0; for(int o=0;o<600;o+=4){float v;memcpy(&v,sp+o,4);v=fabsf(v);if(!(v>0&&v<1e30f))continue; volatile float r=1.0f/v; if(r!=b)continue; int k; for(k=0;k<nc;k++)if(cand[k]==v)break; if(k==nc&&nc<8)cand[nc++]=v;}}
float hypotf(float a,float b){init();ix=b; look(__builtin_frame_address(0),b); if(M()==4){double x=a,y=b;return (float)sqrtf((float)(x*x+y*y));} return realh(a,b);}

static float back(float arg){ // the x that asinh was asked for: 1/x == ix and x + x/(hypot(1,ix)+ix) == arg
 float g=1.0f/ix,best=g;int c=0; float h=realh(1.0f,ix);
 for(int d=-3;d<=3;d++){float v=F(W(g)+d); volatile float r=1.0f/v; if(r!=ix)continue; volatile float q=v/(h+ix); volatile float t=v+q; if(t!=arg)continue; int in=0; for(int k=0;k<nc;k++)in|=cand[k]==v; if(!in)continue; best=v; c++;}
 if(c!=1)n2++; n1++; return best;}
static float rnd(double y){return (float)y;}
__attribute__((destructor)) static void fin(void){fprintf(stderr,"shim: %lu calls, %lu ambiguous\n",n1,n2);}
float log1pf(float x){init();M(); if(mode==0||mode==4){n1++;return real(x);} if(mode==1){n1++;return old_log1pf(x);}
 float a=back(x);
 switch(mode){
 case 2:return asinhf(a);
 case 3:return logf(a+sqrtf(a*a+1.0f));
 case 5:return real(a+a*a/(1.0f+sqrtf(1.0f+a*a)));
 case 6:return old_log1pf(a+a*a/(1.0f+sqrtf(1.0f+a*a)));
 case 7:{ // the classic asinh
   uint32_t ix_=W(a); if(ix_<0x38000000)return a; if(ix_>0x47000000)return logf(a)+6.9314718246e-01f;
   if(ix_>0x40000000)return logf(2.0f*a+1.0f/(sqrtf(a*a+1.0f)+a)); float t=a*a; return old_log1pf(a+t/(1.0f+sqrtf(1.0f+t))); }
 case 8:{uint32_t ix_=W(a); if(ix_<0x38000000)return a; if(ix_>0x47000000)return logf(a)+6.9314718246e-01f;
   if(ix_>0x40000000)return logf(2.0f*a+1.0f/(sqrtf(a*a+1.0f)+a)); float t=a*a; return real(a+t/(1.0f+sqrtf(1.0f+t))); }
 case 9:{float i=1.0f/a; float h=sqrtf(1.0f+i*i); return real(a+a/(h+i));}
 case 10:{float i=1.0f/a; float h=sqrtf(1.0f+i*i); return old_log1pf(a+a/(h+i));}
 case 11:return rnd(log1p((double)x));
 }
 return real(x);}
