use super::*;

#[test]
fn inclusive_provider_totals_do_not_add_cached_tokens_again() {
    use ApiProtocol::{ChatCompletions, Responses};
    for (provider, protocol, usage, cached) in [
        (
            "OpenAI Chat Completions",
            ChatCompletions,
            json!({"prompt_tokens":125,"completion_tokens":10,"total_tokens":135,
                   "prompt_tokens_details":{"cached_tokens":80}}),
            80,
        ),
        (
            "Grok Responses",
            Responses,
            json!({"input_tokens":125,"output_tokens":10,"total_tokens":135,
                   "input_tokens_details":{"cached_tokens":80}}),
            80,
        ),
        (
            "Gemini forwarded usage metadata",
            ChatCompletions,
            json!({"usageMetadata":{"promptTokenCount":125,"cachedContentTokenCount":80,
                                      "totalTokenCount":135}}),
            80,
        ),
        (
            "DeepSeek",
            ChatCompletions,
            json!({"prompt_tokens":125,"prompt_cache_hit_tokens":80,"prompt_cache_miss_tokens":45,
                   "prompt_tokens_details":{"cached_tokens":80}}),
            80,
        ),
        (
            "DeepSeek split fields",
            ChatCompletions,
            json!({"prompt_cache_hit_tokens":0,"prompt_cache_miss_tokens":125}),
            0,
        ),
    ] {
        assert_eq!(
            reported_input_usage(Some(protocol), Some(&usage)),
            RecentRequestUsage {
                actual_input_tokens: Some(125),
                cached_input_tokens: Some(cached),
            },
            "{provider}"
        );
    }
}

#[test]
fn anthropic_actual_input_counts_writes_and_reads_but_cached_counts_only_reads() {
    let usage = json!({"input_tokens":10,"cache_creation_input_tokens":30,
                       "cache_read_input_tokens":60,"output_tokens":20});
    for protocol in [Some(ApiProtocol::AnthropicMessages), None] {
        assert_eq!(
            reported_input_usage(protocol, Some(&usage)),
            RecentRequestUsage {
                actual_input_tokens: Some(100),
                cached_input_tokens: Some(60),
            }
        );
    }
}

#[test]
fn missing_invalid_and_overflowing_usage_stays_unknown() {
    use ApiProtocol::{AnthropicMessages, ChatCompletions, Responses};
    for (protocol, usage, actual, cached) in [
        (Responses, None, None, None),
        (
            ChatCompletions,
            Some(json!({"total_tokens":50,"completion_tokens":7,"prompt_cache_miss_tokens":30})),
            None,
            None,
        ),
        (
            AnthropicMessages,
            Some(json!({"input_tokens":5,"cache_creation_input_tokens":15})),
            None,
            None,
        ),
        (
            AnthropicMessages,
            Some(json!({"input_tokens":5,"cache_read_input_tokens":0})),
            None,
            Some(0),
        ),
        (
            AnthropicMessages,
            Some(
                json!({"input_tokens":u64::MAX,"cache_creation_input_tokens":1,
                        "cache_read_input_tokens":0}),
            ),
            None,
            Some(0),
        ),
        (
            ChatCompletions,
            Some(json!({"prompt_tokens":0,"prompt_tokens_details":{"cached_tokens":0}})),
            Some(0),
            Some(0),
        ),
        (
            Responses,
            Some(json!({"input_tokens":10,"input_tokens_details":{"cached_tokens":-1}})),
            Some(10),
            None,
        ),
    ] {
        assert_eq!(
            reported_input_usage(Some(protocol), usage.as_ref()),
            RecentRequestUsage {
                actual_input_tokens: actual,
                cached_input_tokens: cached,
            },
            "{protocol:?}: {usage:?}"
        );
    }
}
