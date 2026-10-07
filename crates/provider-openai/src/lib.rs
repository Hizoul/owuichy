use conversation_model::{ContentBlock, Conversation, MessageId, MessageRole};
use futures_util::{Stream, StreamExt};
use omarchy_owui_secret_storage::SecretValue;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::pin::Pin;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider base URL must be an HTTP(S) URL without credentials, query, or fragment")]
    InvalidBaseUrl,
    #[error(transparent)]
    Url(#[from] url::ParseError),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    SseUtf8(#[from] std::str::Utf8Error),
    #[error("active branch references missing message {0}")]
    MissingMessage(MessageId),
    #[error("active branch contains a cycle at message {0}")]
    ParentCycle(MessageId),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct ModelInfo {
    pub id: String,
}

#[derive(Deserialize)]
struct ModelsResponse {
    data: Vec<ModelInfo>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatDelta {
    pub content: Option<String>,
    pub reasoning: Option<String>,
    pub finish_reason: Option<String>,
}

pub type ChatStream = Pin<Box<dyn Stream<Item = Result<ChatDelta, ProviderError>> + Send>>;

#[derive(Serialize)]
struct ChatCompletionRequest<'a> {
    model: &'a str,
    messages: Vec<ChatRequestMessage>,
    stream: bool,
}

#[derive(Serialize)]
struct ChatRequestMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct ChatCompletionChunk {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    #[serde(default)]
    delta: ChatDeltaPayload,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct ChatDeltaPayload {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, alias = "reasoning_content")]
    reasoning: Option<String>,
}

pub struct OpenAICompatibleProvider {
    client: Client,
    base_url: Url,
    api_key: Option<SecretValue>,
}

impl OpenAICompatibleProvider {
    pub fn new(base_url: &str, api_key: Option<SecretValue>) -> Result<Self, ProviderError> {
        let mut base_url = Url::parse(base_url)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(ProviderError::InvalidBaseUrl);
        }

        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }

        Ok(Self {
            client: Client::new(),
            base_url,
            api_key,
        })
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let mut request = self.client.get(self.base_url.join("models")?);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose_secret());
        }
        let response = request.send().await?.error_for_status()?;
        Ok(response.json::<ModelsResponse>().await?.data)
    }

    pub async fn stream_chat(
        &self,
        model: &str,
        conversation: &Conversation,
    ) -> Result<ChatStream, ProviderError> {
        let request_body = ChatCompletionRequest {
            model,
            messages: active_branch(conversation)?,
            stream: true,
        };
        let mut request = self
            .client
            .post(self.base_url.join("chat/completions")?)
            .json(&request_body);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose_secret());
        }
        let response = request.send().await?.error_for_status()?;
        let byte_stream = response.bytes_stream();
        let stream = async_stream::stream! {
            futures_util::pin_mut!(byte_stream);
            let mut decoder = SseDecoder::default();
            while let Some(chunk) = byte_stream.next().await {
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(error) => {
                        yield Err(ProviderError::Http(error));
                        return;
                    }
                };
                let deltas = match decoder.feed(&chunk) {
                    Ok(deltas) => deltas,
                    Err(error) => {
                        yield Err(error);
                        return;
                    }
                };
                for delta in deltas {
                    yield Ok(delta);
                }
                if decoder.is_done() {
                    return;
                }
            }
            match decoder.finish() {
                Ok(deltas) => {
                    for delta in deltas {
                        yield Ok(delta);
                    }
                }
                Err(error) => yield Err(error),
            }
        };
        Ok(Box::pin(stream))
    }
}

fn active_branch(conversation: &Conversation) -> Result<Vec<ChatRequestMessage>, ProviderError> {
    let mut messages = Vec::new();
    let mut seen = HashSet::new();
    let mut current = conversation.active_message_id;

    while let Some(id) = current {
        if !seen.insert(id) {
            return Err(ProviderError::ParentCycle(id));
        }
        let message = conversation
            .messages
            .iter()
            .find(|message| message.id == id)
            .ok_or(ProviderError::MissingMessage(id))?;
        let role = match &message.role {
            MessageRole::System => "system",
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
        };
        let mut content = String::new();
        for block in &message.content_blocks {
            match block {
                ContentBlock::Text(text) => content.push_str(text),
                ContentBlock::Attachment(attachment) => {
                    content.push_str("\n\n[Attachment: ");
                    content.push_str(&attachment.name);
                    content.push_str("]\n");
                    content.push_str(&attachment.contents);
                }
                ContentBlock::Reasoning(_) | ContentBlock::Source(_) => {}
            }
        }
        messages.push(ChatRequestMessage {
            role: role.to_owned(),
            content,
        });
        current = message.parent_id;
    }

    messages.reverse();
    Ok(messages)
}

#[derive(Default)]
struct SseDecoder {
    buffer: Vec<u8>,
    data_lines: Vec<String>,
    done: bool,
}

impl SseDecoder {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<ChatDelta>, ProviderError> {
        self.buffer.extend_from_slice(chunk);
        let mut deltas = Vec::new();

        while let Some(newline) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line = self.buffer.drain(..=newline).collect::<Vec<_>>();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(std::str::from_utf8(&line)?, &mut deltas)?;
            if self.done {
                self.buffer.clear();
                break;
            }
        }

        Ok(deltas)
    }

    fn finish(&mut self) -> Result<Vec<ChatDelta>, ProviderError> {
        let mut deltas = Vec::new();
        if !self.buffer.is_empty() {
            let mut line = std::mem::take(&mut self.buffer);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(std::str::from_utf8(&line)?, &mut deltas)?;
        }
        self.finish_event(&mut deltas)?;
        Ok(deltas)
    }

    fn is_done(&self) -> bool {
        self.done
    }

    fn process_line(
        &mut self,
        line: &str,
        deltas: &mut Vec<ChatDelta>,
    ) -> Result<(), ProviderError> {
        if line.is_empty() {
            return self.finish_event(deltas);
        }
        if let Some(data) = line.strip_prefix("data:") {
            self.data_lines
                .push(data.strip_prefix(' ').unwrap_or(data).to_owned());
        }
        Ok(())
    }

    fn finish_event(&mut self, deltas: &mut Vec<ChatDelta>) -> Result<(), ProviderError> {
        if self.done || self.data_lines.is_empty() {
            return Ok(());
        }
        let payload = self.data_lines.join("\n");
        self.data_lines.clear();
        if payload.trim() == "[DONE]" {
            self.done = true;
            return Ok(());
        }

        let chunk = serde_json::from_str::<ChatCompletionChunk>(&payload)?;
        for choice in chunk.choices {
            let delta = ChatDelta {
                content: choice.delta.content,
                reasoning: choice.delta.reasoning,
                finish_reason: choice.finish_reason,
            };
            if delta.content.is_some() || delta.reasoning.is_some() || delta.finish_reason.is_some()
            {
                deltas.push(delta);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{active_branch, ChatDelta, SseDecoder};
    use conversation_model::{ContentBlock, Conversation, MessageRole, TextAttachment};

    #[test]
    fn sse_decoder_handles_split_chunks_and_done_marker() {
        let mut decoder = SseDecoder::default();
        let first = decoder
            .feed(b"data: {\"choices\":[{\"delta\":{\"content\":\"Hel")
            .unwrap();
        assert!(first.is_empty());

        let second = decoder
            .feed(b"lo\"},\"finish_reason\":null}]}\n\ndata: [DONE]\n\n")
            .unwrap();

        assert_eq!(
            second,
            vec![ChatDelta {
                content: Some("Hello".into()),
                reasoning: None,
                finish_reason: None,
            }]
        );
        assert!(decoder.is_done());
    }

    #[test]
    fn direct_prompt_includes_text_attachment_name_and_contents() {
        let mut conversation = Conversation::new("Attachment");
        conversation
            .append_message(
                None,
                MessageRole::User,
                vec![
                    ContentBlock::Text("Summarize".into()),
                    ContentBlock::Attachment(TextAttachment {
                        name: "notes.md".into(),
                        media_type: "text/markdown".into(),
                        contents: "# details".into(),
                    }),
                ],
                None,
                None,
            )
            .unwrap();

        let messages = active_branch(&conversation).unwrap();
        assert_eq!(
            messages[0].content,
            "Summarize\n\n[Attachment: notes.md]\n# details"
        );
    }

    #[test]
    fn direct_prompt_uses_active_branch_with_reasoning_bearing_answer() {
        let mut conversation = Conversation::new("Reasoning continuation");
        let question = conversation
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("What is 17 × 23?".into())],
                None,
                None,
            )
            .unwrap();
        let reasoning_answer = conversation
            .append_message(
                Some(question),
                MessageRole::Assistant,
                vec![
                    ContentBlock::Reasoning("Private intermediate reasoning".into()),
                    ContentBlock::Text("391".into()),
                ],
                Some("openwebui".into()),
                Some("nemotron-3-nano:30b".into()),
            )
            .unwrap();
        let followup = conversation
            .append_message(
                Some(reasoning_answer),
                MessageRole::User,
                vec![ContentBlock::Text("Add one to that result.".into())],
                None,
                None,
            )
            .unwrap();
        let active_answer = conversation
            .append_message(
                Some(followup),
                MessageRole::Assistant,
                vec![ContentBlock::Text("392".into())],
                Some("openai-compatible".into()),
                Some("nemotron-3-nano:30b-cloud".into()),
            )
            .unwrap();
        conversation
            .append_message(
                Some(reasoning_answer),
                MessageRole::User,
                vec![ContentBlock::Text("Use another branch.".into())],
                None,
                None,
            )
            .unwrap();
        conversation.active_message_id = Some(active_answer);

        let messages = active_branch(&conversation).unwrap();

        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].content, "What is 17 × 23?");
        assert_eq!(messages[1].role, "assistant");
        assert_eq!(messages[1].content, "391");
        assert_eq!(messages[2].content, "Add one to that result.");
        assert_eq!(messages[3].content, "392");
        assert!(messages
            .iter()
            .all(|message| !message.content.contains("Private intermediate reasoning")));
        assert!(messages
            .iter()
            .all(|message| !message.content.contains("Use another branch.")));
    }
}
