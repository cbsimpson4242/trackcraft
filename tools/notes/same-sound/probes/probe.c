// Writes the bits of every maths function over fixed inputs, one file per function.
#define _GNU_SOURCE
#include <math.h>
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#define N 400000
static uint64_t seed=12345; static double u(void){seed=seed*6364136223846793005ull+1442695040888963407ull;return (seed>>11)*0x1p-53;}
static double A[N],B[N];
static char dir[400];
static FILE*op(const char*n){char p[500];snprintf(p,500,"%s/%s",dir,n);return fopen(p,"wb");}
#define D1(name,lo,hi,ex) {seed=1;FILE*f=op(#name);for(int i=0;i<N;i++){double x=(lo)+((hi)-(lo))*u();double y=ex;uint64_t b;memcpy(&b,&y,8);fwrite(&b,8,1,f);}fclose(f);}
#define S1(name,lo,hi,ex) {seed=1;FILE*f=op(#name);for(int i=0;i<N;i++){float x=(float)((lo)+((hi)-(lo))*u());float y=ex;uint32_t b;memcpy(&b,&y,4);fwrite(&b,4,1,f);}fclose(f);}
static float ash(float s){float a=fabsf(s),i=1.0f/a;return copysignf(log1pf(a+(a/(hypotf(1.0f,i)+i))),s);}
static double ashd(double s){double a=fabs(s),i=1.0/a;return copysign(log1p(a+(a/(hypot(1.0,i)+i))),s);}
int main(int c,char**v){strcpy(dir,v[1]);
S1(sinf,-30,30,sinf(x)) S1(cosf,-30,30,cosf(x)) S1(tanf,-1.5,1.5,tanf(x)) S1(expf,-20,20,expf(x)) S1(exp2f,-20,20,exp2f(x))
S1(logf,1e-6,20,logf(x)) S1(log2f,1e-6,20,log2f(x)) S1(log10f,1e-6,20,log10f(x)) S1(tanhf,-6,6,tanhf(x)) S1(expm1f,-3,3,expm1f(x))
S1(log1pf,-0.9,8,log1pf(x)) S1(atanf,-9,9,atanf(x)) S1(atan2f,-9,9,atan2f(x,0.7f)) S1(cbrtf,-9,9,cbrtf(x)) S1(hypotf,-9,9,hypotf(1.0f,x))
S1(sinhf,-6,6,sinhf(x)) S1(coshf,-6,6,coshf(x)) S1(asinf,-1,1,asinf(x)) S1(acosf,-1,1,acosf(x)) S1(rust_asinhf,-20,20,ash(x))
S1(powf_0p7,1e-6,60,powf(x,0.7f)) S1(powf_2p5,1e-6,60,powf(x,2.5f)) S1(powf_0p4,1e-6,60,powf(x,0.4f)) S1(powf_10x,-6,2,powf(10.0f,x)) S1(powf_2p2,1e-6,9,powf(x,2.2f)) S1(powf_24x,0,1,powf(24.0f,x))
D1(sin,-30,30,sin(x)) D1(cos,-30,30,cos(x)) D1(tan,-1.5,1.5,tan(x)) D1(exp,-20,20,exp(x)) D1(exp2,-20,20,exp2(x))
D1(log,1e-6,20,log(x)) D1(log2,1e-6,20,log2(x)) D1(log10,1e-6,20,log10(x)) D1(tanh,-6,6,tanh(x)) D1(expm1,-3,3,expm1(x))
D1(log1p,-0.9,8,log1p(x)) D1(atan,-9,9,atan(x)) D1(atan2,-9,9,atan2(x,0.7)) D1(cbrt,-9,9,cbrt(x)) D1(hypot,-9,9,hypot(1.0,x))
D1(sinh,-6,6,sinh(x)) D1(cosh,-6,6,cosh(x)) D1(rust_asinh,-20,20,ashd(x))
D1(pow_0p7,1e-6,60,pow(x,0.7)) D1(pow_10x,-6,2,pow(10.0,x)) D1(pow_2p5,1e-6,60,pow(x,2.5))
return 0;}
