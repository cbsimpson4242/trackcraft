/* SPDX-License-Identifier: GPL-3.0-or-later
 * The further parts of the CLAP interface that the guests use. With -DOFFICIAL
 * the format's own headers take their place. */
#ifndef OFFICIAL
typedef struct { uint8_t alpha, red, green, blue; } clap_color_t;
typedef struct { clap_event_header_t header; uint16_t port_index; const uint8_t *buffer; uint32_t size; } clap_event_midi_sysex_t;
typedef struct { char name[256]; int16_t port, key, channel; } clap_note_name_t;
typedef struct { uint32_t (*count)(const clap_plugin_t *); bool (*get)(const clap_plugin_t *, uint32_t, clap_note_name_t *); } clap_plugin_note_name_t;
typedef struct { void (*changed)(const clap_host_t *); } clap_host_note_name_t;
typedef struct { char section_name[256]; uint32_t page_id; char page_name[256]; uint32_t param_ids[8]; bool is_for_preset; } clap_remote_controls_page_t;
typedef struct { uint32_t (*count)(const clap_plugin_t *); bool (*get)(const clap_plugin_t *, uint32_t, clap_remote_controls_page_t *); } clap_plugin_remote_controls_t;
typedef struct { void (*changed)(const clap_host_t *); void (*suggest_page)(const clap_host_t *, uint32_t); } clap_host_remote_controls_t;
typedef struct {
    void (*set_mapping)(const clap_plugin_t *, uint32_t, bool, const clap_color_t *, const char *, const char *);
    void (*set_automation)(const clap_plugin_t *, uint32_t, uint32_t, const clap_color_t *);
} clap_plugin_param_indication_t;
typedef struct { uint64_t flags; char name[256]; clap_color_t color; int32_t audio_channel_count; const char *audio_port_type; } clap_track_info_t;
typedef struct { void (*changed)(const clap_plugin_t *); } clap_plugin_track_info_t;
typedef struct { bool (*get)(const clap_host_t *, clap_track_info_t *); } clap_host_track_info_t;
typedef struct { uint32_t voice_count, voice_capacity; uint64_t flags; } clap_voice_info_t;
typedef struct { bool (*get)(const clap_plugin_t *, clap_voice_info_t *); } clap_plugin_voice_info_t;
typedef struct { void (*changed)(const clap_host_t *); } clap_host_voice_info_t;
typedef struct { void (*exec)(const clap_plugin_t *, uint32_t); } clap_plugin_thread_pool_t;
typedef struct { bool (*request_exec)(const clap_host_t *, uint32_t); } clap_host_thread_pool_t;
typedef struct {
    uint32_t id; char name[256]; uint32_t input_port_count, output_port_count;
    bool has_main_input; uint32_t main_input_channel_count; const char *main_input_port_type;
    bool has_main_output; uint32_t main_output_channel_count; const char *main_output_port_type;
} clap_audio_ports_config_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *); bool (*get)(const clap_plugin_t *, uint32_t, clap_audio_ports_config_t *);
    bool (*select)(const clap_plugin_t *, uint32_t);
} clap_plugin_audio_ports_config_t;
typedef struct {
    uint32_t (*current_config)(const clap_plugin_t *);
    bool (*get)(const clap_plugin_t *, uint32_t, uint32_t, bool, clap_audio_port_info_t *);
} clap_plugin_audio_ports_config_info_t;
typedef struct { bool (*can_activate_while_processing)(const clap_plugin_t *); bool (*set_active)(const clap_plugin_t *, bool, uint32_t, bool, uint32_t); } clap_plugin_audio_ports_activation_t;
typedef struct { bool is_input; uint32_t port_index, channel_count; const char *port_type; const void *port_details; } clap_audio_port_configuration_request_t;
typedef struct {
    bool (*can_apply_configuration)(const clap_plugin_t *, const clap_audio_port_configuration_request_t *, uint32_t);
    bool (*apply_configuration)(const clap_plugin_t *, const clap_audio_port_configuration_request_t *, uint32_t);
} clap_plugin_configurable_audio_ports_t;
typedef struct { bool (*save)(const clap_plugin_t *, const clap_ostream_t *, uint32_t); bool (*load)(const clap_plugin_t *, const clap_istream_t *, uint32_t); } clap_plugin_state_context_t;
typedef struct { uint32_t kind, id; } clap_context_menu_target_t;
typedef struct { const char *label; bool is_enabled; uint32_t action_id; } clap_context_menu_entry_t;
typedef struct { const char *label; bool is_enabled, is_checked; uint32_t action_id; } clap_context_menu_check_entry_t;
typedef struct { const char *title; bool is_enabled; } clap_context_menu_item_title_t;
typedef struct { const char *label; bool is_enabled; } clap_context_menu_submenu_t;
typedef struct clap_context_menu_builder {
    void *ctx; bool (*add_item)(const struct clap_context_menu_builder *, uint32_t, const void *);
    bool (*supports)(const struct clap_context_menu_builder *, uint32_t);
} clap_context_menu_builder_t;
typedef struct {
    bool (*populate)(const clap_plugin_t *, const clap_context_menu_target_t *, const clap_context_menu_builder_t *);
    bool (*perform)(const clap_plugin_t *, const clap_context_menu_target_t *, uint32_t);
} clap_plugin_context_menu_t;
typedef struct {
    bool (*populate)(const clap_host_t *, const clap_context_menu_target_t *, const clap_context_menu_builder_t *);
    bool (*perform)(const clap_host_t *, const clap_context_menu_target_t *, uint32_t);
    bool (*can_popup)(const clap_host_t *); bool (*popup)(const clap_host_t *, const clap_context_menu_target_t *, int32_t, int32_t, int32_t);
} clap_host_context_menu_t;
typedef struct { void (*log)(const clap_host_t *, int32_t, const char *); } clap_host_log_t;
typedef struct { void (*changed)(const clap_host_t *); } clap_host_tail_t;
#endif
