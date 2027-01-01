/* SPDX-License-Identifier: GPL-3.0-or-later
 * The parts of the binary VST3 interface that the synthetic plugins use. */
#define _GNU_SOURCE
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define EXPORT __attribute__((visibility("default")))
typedef uint8_t uid[16];
#define UID(a, b, c, d) { \
    (a) >> 24 & 255, (a) >> 16 & 255, (a) >> 8 & 255, (a) & 255, (b) >> 24 & 255, (b) >> 16 & 255, (b) >> 8 & 255, (b) & 255, \
    (c) >> 24 & 255, (c) >> 16 & 255, (c) >> 8 & 255, (c) & 255, (d) >> 24 & 255, (d) >> 16 & 255, (d) >> 8 & 255, (d) & 255}
__attribute__((unused)) static const uid unknown_id = UID(0u, 0u, 0xC0000000u, 0x46u), factory_id = UID(0x7A4D811Cu, 0x52114A1Fu, 0xAED9D2EEu, 0x0B43BF9Fu),
    base_id = UID(0x22888DDBu, 0x156E45AEu, 0x8358B348u, 0x08190625u), component_id = UID(0xE831FF31u, 0xF2D54301u, 0x928EBBEEu, 0x25697802u),
    processor_id = UID(0x42043F99u, 0xB7DA453Cu, 0xA569E79Du, 0x9AAEC33Du), controller_id = UID(0xDCD7BBE3u, 0x7742448Du, 0xA874AACCu, 0x979C759Eu),
    connection_id = UID(0x70A4156Fu, 0x6E6E4026u, 0x989148BFu, 0xAA60D8D1u), app_id = UID(0x58E595CCu, 0xDB2D4969u, 0x8B6AAF8Cu, 0x36A664E5u),
    factory2_id = UID(0x0007B650u, 0xF24B4C0Bu, 0xA464EDB9u, 0xF00B2ABBu), events_id = UID(0x3A2C4214u, 0x346349FEu, 0xB2C4F397u, 0xB9695A44u),
    message_id = UID(0x936F033Bu, 0xC6C047DBu, 0xBB0882F8u, 0x13C1E613u);

#define BASE int32_t (*queryInterface)(void *, const uid, void **); uint32_t (*addRef)(void *); uint32_t (*release)(void *);
typedef struct { BASE } UnknownV;
typedef struct { char vendor[64], url[256], email[128]; int32_t flags; } FactoryInfo;
typedef struct { uid cid; int32_t cardinality; char category[32], name[64]; } ClassInfo;
typedef struct { uid cid; int32_t cardinality; char category[32], name[64]; uint32_t classFlags; char subCategories[128], vendor[64], version[64], sdkVersion[64]; } ClassInfo2;
typedef struct { BASE
    int32_t (*getFactoryInfo)(void *, FactoryInfo *);
    int32_t (*countClasses)(void *);
    int32_t (*getClassInfo)(void *, int32_t, ClassInfo *);
    int32_t (*createInstance)(void *, const char *, const char *, void **);
    int32_t (*getClassInfo2)(void *, int32_t, ClassInfo2 *);
} FactoryV;
typedef struct { BASE
    int32_t (*read)(void *, void *, int32_t, int32_t *);
    int32_t (*write)(void *, void *, int32_t, int32_t *);
    int32_t (*seek)(void *, int64_t, int32_t, int64_t *);
    int32_t (*tell)(void *, int64_t *);
} StreamV;
typedef struct { int32_t mediaType, direction, channelCount; uint16_t name[128]; int32_t busType; uint32_t flags; } BusInfo;
typedef struct { BASE
    int32_t (*initialize)(void *, void *);
    int32_t (*terminate)(void *);
    int32_t (*getControllerClassId)(void *, uid);
    int32_t (*setIoMode)(void *, int32_t);
    int32_t (*getBusCount)(void *, int32_t, int32_t);
    int32_t (*getBusInfo)(void *, int32_t, int32_t, int32_t, BusInfo *);
    int32_t (*getRoutingInfo)(void *, void *, void *);
    int32_t (*activateBus)(void *, int32_t, int32_t, int32_t, uint8_t);
    int32_t (*setActive)(void *, uint8_t);
    int32_t (*setState)(void *, void *);
    int32_t (*getState)(void *, void *);
} ComponentV;
typedef struct { int32_t processMode, symbolicSampleSize, maxSamplesPerBlock; double sampleRate; } Setup;
typedef struct { int32_t numChannels; uint64_t silenceFlags; float **channelBuffers32; } Buffers;
typedef struct {
    uint32_t state; double sampleRate; int64_t projectTimeSamples, systemTime, continousTimeSamples;
    double projectTimeMusic, barPositionMusic, cycleStartMusic, cycleEndMusic, tempo;
    int32_t timeSigNumerator, timeSigDenominator; struct { uint8_t key, root; int16_t mask; } chord;
    int32_t smpteOffsetSubframes; struct { uint32_t rate, flags; } frameRate; int32_t samplesToNextClock;
} Context;
typedef struct {
    int32_t processMode, symbolicSampleSize, numSamples, numInputs, numOutputs;
    Buffers *inputs, *outputs; void *inputParameterChanges, *outputParameterChanges, *inputEvents, *outputEvents;
    Context *processContext;
} Data;
typedef struct { BASE
    int32_t (*setBusArrangements)(void *, uint64_t *, int32_t, uint64_t *, int32_t);
    int32_t (*getBusArrangement)(void *, int32_t, int32_t, uint64_t *);
    int32_t (*canProcessSampleSize)(void *, int32_t);
    uint32_t (*getLatencySamples)(void *);
    int32_t (*setupProcessing)(void *, Setup *);
    int32_t (*setProcessing)(void *, uint8_t);
    int32_t (*process)(void *, Data *);
    uint32_t (*getTailSamples)(void *);
} ProcessorV;
typedef struct { uint32_t id; uint16_t title[128], shortTitle[128], units[128]; int32_t stepCount; double defaultNormalizedValue; int32_t unitId, flags; } ParameterInfo;
typedef struct { BASE
    int32_t (*initialize)(void *, void *);
    int32_t (*terminate)(void *);
    int32_t (*setComponentState)(void *, void *);
    int32_t (*setState)(void *, void *);
    int32_t (*getState)(void *, void *);
    int32_t (*getParameterCount)(void *);
    int32_t (*getParameterInfo)(void *, int32_t, ParameterInfo *);
    int32_t (*getParamStringByValue)(void *, uint32_t, double, uint16_t *);
    int32_t (*getParamValueByString)(void *, uint32_t, uint16_t *, double *);
    double (*normalizedParamToPlain)(void *, uint32_t, double);
    double (*plainParamToNormalized)(void *, uint32_t, double);
    double (*getParamNormalized)(void *, uint32_t);
    int32_t (*setParamNormalized)(void *, uint32_t, double);
    int32_t (*setComponentHandler)(void *, void *);
    void *(*createView)(void *, const char *);
} ControllerV;
typedef struct { BASE
    int32_t (*connect)(void *, void *);
    int32_t (*disconnect)(void *, void *);
    int32_t (*notify)(void *, void *);
} ConnectionV;
typedef struct { BASE
    int32_t (*getName)(void *, uint16_t *);
    int32_t (*createInstance)(void *, const uid, const uid, void **);
} AppV;
typedef struct { BASE
    const char *(*getMessageID)(void *);
    void (*setMessageID)(void *, const char *);
    void *(*getAttributes)(void *);
} MessageV;
typedef struct { BASE
    int32_t (*setInt)(void *, const char *, int64_t);
    int32_t (*getInt)(void *, const char *, int64_t *);
    int32_t (*setFloat)(void *, const char *, double);
    int32_t (*getFloat)(void *, const char *, double *);
    int32_t (*setString)(void *, const char *, const uint16_t *);
    int32_t (*getString)(void *, const char *, uint16_t *, uint32_t);
    int32_t (*setBinary)(void *, const char *, const void *, uint32_t);
    int32_t (*getBinary)(void *, const char *, const void **, uint32_t *);
} AttributesV;
typedef struct { BASE
    int32_t (*getParameterCount)(void *);
    void *(*getParameterData)(void *, int32_t);
    void *(*addParameterData)(void *, const uint32_t *, int32_t *);
} ChangesV;
typedef struct { BASE
    uint32_t (*getParameterId)(void *);
    int32_t (*getPointCount)(void *);
    int32_t (*getPoint)(void *, int32_t, int32_t *, double *);
    int32_t (*addPoint)(void *, int32_t, double, int32_t *);
} QueueV;
typedef struct {
    int32_t busIndex, sampleOffset; double ppqPosition; uint16_t flags, type;
    union {
        struct { int16_t channel, pitch; float tuning, velocity; int32_t length, noteId; } noteOn;
        struct { int16_t channel, pitch; float velocity; int32_t noteId; float tuning; } noteOff;
        struct { uint32_t size, type; const uint8_t *bytes; } data;
        struct { int16_t channel, pitch; float pressure; int32_t noteId; } polyPressure;
        struct { uint32_t typeId; int32_t noteId; double value; } expression;
        struct { uint32_t typeId; int32_t noteId; uint32_t textLen; const uint16_t *text; } text;
    };
} Event;
typedef struct { BASE
    int32_t (*getEventCount)(void *);
    int32_t (*getEvent)(void *, int32_t, Event *);
    int32_t (*addEvent)(void *, Event *);
} EventsV;
typedef struct { int32_t left, top, right, bottom; } Rect;
typedef struct { BASE
    int32_t (*isPlatformTypeSupported)(void *, const char *);
    int32_t (*attached)(void *, void *, const char *);
    int32_t (*removed)(void *);
    int32_t (*onWheel)(void *, float);
    int32_t (*onKeyDown)(void *, uint16_t, int16_t, int16_t);
    int32_t (*onKeyUp)(void *, uint16_t, int16_t, int16_t);
    int32_t (*getSize)(void *, Rect *);
    int32_t (*onSize)(void *, Rect *);
    int32_t (*onFocus)(void *, uint8_t);
    int32_t (*setFrame)(void *, void *);
    int32_t (*canResize)(void *);
    int32_t (*checkSizeConstraint)(void *, Rect *);
} ViewV;
typedef struct { BASE int32_t (*resizeView)(void *, void *, Rect *); } FrameV;
typedef struct { BASE
    int32_t (*registerEventHandler)(void *, void *, int);
    int32_t (*unregisterEventHandler)(void *, void *);
    int32_t (*registerTimer)(void *, void *, uint64_t);
    int32_t (*unregisterTimer)(void *, void *);
} LoopV;
typedef struct { BASE void (*onFDIsSet)(void *, int); } EventHandlerV;
typedef struct { BASE void (*onTimer)(void *); } TimerHandlerV;
typedef struct { BASE
    int32_t (*beginEdit)(void *, uint32_t);
    int32_t (*performEdit)(void *, uint32_t, double);
    int32_t (*endEdit)(void *, uint32_t);
    int32_t (*restartComponent)(void *, int32_t);
} HandlerV;
/* The rates that a project can have. */
static inline int runs_at(double rate) { return rate == 44100 || rate == 48000 || rate == 88200 || rate == 96000 || rate == 176400 || rate == 192000; }
