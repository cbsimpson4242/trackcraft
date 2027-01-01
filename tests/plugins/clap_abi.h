/* SPDX-License-Identifier: GPL-3.0-or-later
 * The parts of the CLAP interface that the synthetic plugins use. With
 * -DOFFICIAL the format's own headers take their place. */
#ifdef OFFICIAL
#include <clap/clap.h>
#else
#include <stdbool.h>
#include <stdint.h>
typedef struct { uint32_t major, minor, revision; } clap_version_t;
typedef struct clap_host {
    clap_version_t clap_version; void *host_data;
    const char *name, *vendor, *url, *version;
    const void *(*get_extension)(const struct clap_host *, const char *);
    void (*request_restart)(const struct clap_host *);
    void (*request_process)(const struct clap_host *);
    void (*request_callback)(const struct clap_host *);
} clap_host_t;
typedef struct {
    clap_version_t clap_version;
    const char *id, *name, *vendor, *url, *manual_url, *support_url, *version, *description;
    const char *const *features;
} clap_plugin_descriptor_t;
typedef struct { float **data32; double **data64; uint32_t channel_count, latency; uint64_t constant_mask; } clap_audio_buffer_t;
typedef struct { uint32_t size, time; uint16_t space_id, type; uint32_t flags; } clap_event_header_t;
typedef struct {
    clap_event_header_t header; uint32_t param_id; void *cookie;
    int32_t note_id; int16_t port_index, channel, key; double value;
} clap_event_param_value_t;
typedef struct { clap_event_header_t header; int32_t note_id; int16_t port_index, channel, key; double velocity; } clap_event_note_t;
typedef struct { clap_event_header_t header; uint16_t port_index; uint8_t data[3]; } clap_event_midi_t;
typedef struct {
    clap_event_header_t header; uint32_t flags; int64_t song_pos_beats, song_pos_seconds;
    double tempo, tempo_inc;
    int64_t loop_start_beats, loop_end_beats, loop_start_seconds, loop_end_seconds, bar_start;
    int32_t bar_number; uint16_t tsig_num, tsig_denom;
} clap_event_transport_t;
typedef struct clap_input_events {
    void *ctx; uint32_t (*size)(const struct clap_input_events *);
    const clap_event_header_t *(*get)(const struct clap_input_events *, uint32_t);
} clap_input_events_t;
typedef struct clap_output_events {
    void *ctx; bool (*try_push)(const struct clap_output_events *, const clap_event_header_t *);
} clap_output_events_t;
typedef struct {
    int64_t steady_time; uint32_t frames_count; const clap_event_transport_t *transport;
    const clap_audio_buffer_t *audio_inputs; clap_audio_buffer_t *audio_outputs;
    uint32_t audio_inputs_count, audio_outputs_count;
    const clap_input_events_t *in_events; const clap_output_events_t *out_events;
} clap_process_t;
typedef struct clap_plugin {
    const clap_plugin_descriptor_t *desc; void *plugin_data;
    bool (*init)(const struct clap_plugin *);
    void (*destroy)(const struct clap_plugin *);
    bool (*activate)(const struct clap_plugin *, double, uint32_t, uint32_t);
    void (*deactivate)(const struct clap_plugin *);
    bool (*start_processing)(const struct clap_plugin *);
    void (*stop_processing)(const struct clap_plugin *);
    void (*reset)(const struct clap_plugin *);
    int32_t (*process)(const struct clap_plugin *, const clap_process_t *);
    const void *(*get_extension)(const struct clap_plugin *, const char *);
    void (*on_main_thread)(const struct clap_plugin *);
} clap_plugin_t;
typedef struct clap_plugin_factory {
    uint32_t (*get_plugin_count)(const struct clap_plugin_factory *);
    const clap_plugin_descriptor_t *(*get_plugin_descriptor)(const struct clap_plugin_factory *, uint32_t);
    const clap_plugin_t *(*create_plugin)(const struct clap_plugin_factory *, const clap_host_t *, const char *);
} clap_plugin_factory_t;
typedef struct {
    clap_version_t clap_version; bool (*init)(const char *); void (*deinit)(void);
    const void *(*get_factory)(const char *);
} clap_plugin_entry_t;
typedef struct { uint32_t id; char name[256]; uint32_t flags, channel_count; const char *port_type; uint32_t in_place_pair; } clap_audio_port_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *, bool);
    bool (*get)(const clap_plugin_t *, uint32_t, bool, clap_audio_port_info_t *);
} clap_plugin_audio_ports_t;
typedef struct { uint32_t id, supported_dialects, preferred_dialect; char name[256]; } clap_note_port_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *, bool);
    bool (*get)(const clap_plugin_t *, uint32_t, bool, clap_note_port_info_t *);
} clap_plugin_note_ports_t;
typedef struct { uint32_t (*supported_dialects)(const clap_host_t *); void (*rescan)(const clap_host_t *, uint32_t); } clap_host_note_ports_t;
typedef struct {
    uint32_t id, flags; void *cookie; char name[256], module[1024];
    double min_value, max_value, default_value;
} clap_param_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *);
    bool (*get_info)(const clap_plugin_t *, uint32_t, clap_param_info_t *);
    bool (*get_value)(const clap_plugin_t *, uint32_t, double *);
    bool (*value_to_text)(const clap_plugin_t *, uint32_t, double, char *, uint32_t);
    bool (*text_to_value)(const clap_plugin_t *, uint32_t, const char *, double *);
    void (*flush)(const clap_plugin_t *, const clap_input_events_t *, const clap_output_events_t *);
} clap_plugin_params_t;
typedef struct clap_istream { void *ctx; int64_t (*read)(const struct clap_istream *, void *, uint64_t); } clap_istream_t;
typedef struct clap_ostream { void *ctx; int64_t (*write)(const struct clap_ostream *, const void *, uint64_t); } clap_ostream_t;
typedef struct {
    bool (*save)(const clap_plugin_t *, const clap_ostream_t *);
    bool (*load)(const clap_plugin_t *, const clap_istream_t *);
} clap_plugin_state_t;
typedef struct { uint32_t (*get)(const clap_plugin_t *); } clap_plugin_latency_t;
typedef struct {
    bool (*is_main_thread)(const clap_host_t *); bool (*is_audio_thread)(const clap_host_t *);
} clap_host_thread_check_t;
typedef struct { const char *api; union { unsigned long x11; void *ptr; }; } clap_window_t;
typedef struct { bool can_resize_horizontally, can_resize_vertically, preserve_aspect_ratio; uint32_t aspect_ratio_width, aspect_ratio_height; } clap_gui_resize_hints_t;
typedef struct {
    bool (*is_api_supported)(const clap_plugin_t *, const char *, bool);
    bool (*get_preferred_api)(const clap_plugin_t *, const char **, bool *);
    bool (*create)(const clap_plugin_t *, const char *, bool);
    void (*destroy)(const clap_plugin_t *);
    bool (*set_scale)(const clap_plugin_t *, double);
    bool (*get_size)(const clap_plugin_t *, uint32_t *, uint32_t *);
    bool (*can_resize)(const clap_plugin_t *);
    bool (*get_resize_hints)(const clap_plugin_t *, clap_gui_resize_hints_t *);
    bool (*adjust_size)(const clap_plugin_t *, uint32_t *, uint32_t *);
    bool (*set_size)(const clap_plugin_t *, uint32_t, uint32_t);
    bool (*set_parent)(const clap_plugin_t *, const clap_window_t *);
    bool (*set_transient)(const clap_plugin_t *, const clap_window_t *);
    void (*suggest_title)(const clap_plugin_t *, const char *);
    bool (*show)(const clap_plugin_t *);
    bool (*hide)(const clap_plugin_t *);
} clap_plugin_gui_t;
typedef struct {
    void (*resize_hints_changed)(const clap_host_t *);
    bool (*request_resize)(const clap_host_t *, uint32_t, uint32_t);
    bool (*request_show)(const clap_host_t *);
    bool (*request_hide)(const clap_host_t *);
    void (*closed)(const clap_host_t *, bool);
} clap_host_gui_t;
typedef struct { void (*on_timer)(const clap_plugin_t *, uint32_t); } clap_plugin_timer_support_t;
typedef struct { bool (*register_timer)(const clap_host_t *, uint32_t, uint32_t *); bool (*unregister_timer)(const clap_host_t *, uint32_t); } clap_host_timer_support_t;
typedef struct { void (*on_fd)(const clap_plugin_t *, int, uint32_t); } clap_plugin_posix_fd_support_t;
typedef struct {
    bool (*register_fd)(const clap_host_t *, int, uint32_t); bool (*modify_fd)(const clap_host_t *, int, uint32_t);
    bool (*unregister_fd)(const clap_host_t *, int);
} clap_host_posix_fd_support_t;
typedef struct { clap_event_header_t header; uint32_t param_id; } clap_event_param_gesture_t;
typedef struct { clap_event_header_t header; int32_t expression_id, note_id; int16_t port_index, channel, key; double value; } clap_event_note_expression_t;
typedef struct {
    void (*rescan)(const clap_host_t *, uint32_t); void (*clear)(const clap_host_t *, uint32_t, uint32_t);
    void (*request_flush)(const clap_host_t *);
} clap_host_params_t;
typedef struct { void (*mark_dirty)(const clap_host_t *); } clap_host_state_t;
typedef struct { void (*changed)(const clap_host_t *); } clap_host_latency_t;
typedef struct { uint32_t (*get)(const clap_plugin_t *); } clap_plugin_tail_t;
typedef struct { bool (*from_location)(const clap_plugin_t *, uint32_t, const char *, const char *); } clap_plugin_preset_load_t;
typedef struct {
    void (*on_error)(const clap_host_t *, uint32_t, const char *, const char *, int32_t, const char *);
    void (*loaded)(const clap_host_t *, uint32_t, const char *, const char *);
} clap_host_preset_load_t;
typedef struct { const char *abi, *id; } clap_universal_plugin_id_t;
typedef struct clap_preset_discovery_metadata_receiver {
    void *receiver_data;
    void (*on_error)(const struct clap_preset_discovery_metadata_receiver *, int32_t, const char *);
    bool (*begin_preset)(const struct clap_preset_discovery_metadata_receiver *, const char *, const char *);
    void (*add_plugin_id)(const struct clap_preset_discovery_metadata_receiver *, const clap_universal_plugin_id_t *);
    void (*set_soundpack_id)(const struct clap_preset_discovery_metadata_receiver *, const char *);
    void (*set_flags)(const struct clap_preset_discovery_metadata_receiver *, uint32_t);
    void (*add_creator)(const struct clap_preset_discovery_metadata_receiver *, const char *);
    void (*set_description)(const struct clap_preset_discovery_metadata_receiver *, const char *);
    void (*set_timestamps)(const struct clap_preset_discovery_metadata_receiver *, uint64_t, uint64_t);
    void (*add_feature)(const struct clap_preset_discovery_metadata_receiver *, const char *);
    void (*add_extra_info)(const struct clap_preset_discovery_metadata_receiver *, const char *, const char *);
} clap_preset_discovery_metadata_receiver_t;
typedef struct { const char *name, *description, *file_extension; } clap_preset_discovery_filetype_t;
typedef struct { uint32_t flags; const char *name; uint32_t kind; const char *location; } clap_preset_discovery_location_t;
typedef struct { clap_version_t clap_version; const char *id, *name, *vendor; } clap_preset_discovery_provider_descriptor_t;
typedef struct clap_preset_discovery_provider {
    const clap_preset_discovery_provider_descriptor_t *desc; void *provider_data;
    bool (*init)(const struct clap_preset_discovery_provider *);
    void (*destroy)(const struct clap_preset_discovery_provider *);
    bool (*get_metadata)(const struct clap_preset_discovery_provider *, uint32_t, const char *, const clap_preset_discovery_metadata_receiver_t *);
    const void *(*get_extension)(const struct clap_preset_discovery_provider *, const char *);
} clap_preset_discovery_provider_t;
typedef struct clap_preset_discovery_indexer {
    clap_version_t clap_version; const char *name, *vendor, *url, *version; void *indexer_data;
    bool (*declare_filetype)(const struct clap_preset_discovery_indexer *, const clap_preset_discovery_filetype_t *);
    bool (*declare_location)(const struct clap_preset_discovery_indexer *, const clap_preset_discovery_location_t *);
    bool (*declare_soundpack)(const struct clap_preset_discovery_indexer *, const void *);
    const void *(*get_extension)(const struct clap_preset_discovery_indexer *, const char *);
} clap_preset_discovery_indexer_t;
typedef struct clap_preset_discovery_factory {
    uint32_t (*count)(const struct clap_preset_discovery_factory *);
    const clap_preset_discovery_provider_descriptor_t *(*get_descriptor)(const struct clap_preset_discovery_factory *, uint32_t);
    const clap_preset_discovery_provider_t *(*create)(const struct clap_preset_discovery_factory *, const clap_preset_discovery_indexer_t *, const char *);
} clap_preset_discovery_factory_t;
typedef struct {
    clap_event_header_t header; uint32_t param_id; void *cookie;
    int32_t note_id; int16_t port_index, channel, key; double amount;
} clap_event_param_mod_t;
typedef struct { uint32_t voice_count, voice_capacity; uint64_t flags; } clap_voice_info_t;
typedef struct { bool (*get)(const clap_plugin_t *, clap_voice_info_t *); } clap_plugin_voice_info_t;
/* The rates that a project can have. */
static inline int runs_at(double rate) { return rate == 44100 || rate == 48000 || rate == 88200 || rate == 96000 || rate == 176400 || rate == 192000; }
#define CLAP_EXPORT __attribute__((visibility("default")))
#endif
