//! Viewer input: the viewer's intents go straight to the instance's intent
//! channel, and every refusal is recorded as a notice.

use lattice_deck_bridge::InputError;
use lattice_deck_model::DeckModel;
use lattice_input_events::decode_event;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_workspace::InstanceId;

use super::DeckSession;
use crate::error::{InputOutcome, SessionInputError};
use crate::intent_channel::open_intent_channel;
use crate::queue::{DECK_CHANNEL_STREAMS_MAX, INTENT_QUEUE_FULL, intent_label};

/// The `/instances`, `/workspace`, and `/projects` subscriptions.
const PLATFORM_STREAMS: usize = 3;

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    pub(super) fn deliver(
        &mut self,
        model: &mut DeckModel,
        iid: &InstanceId,
        bytes: &[u8],
    ) -> Result<InputOutcome, SessionInputError> {
        let record = decode_event(bytes)
            .map_err(|error| self.refuse(model, iid, "", InputError::InvalidEvent(error), None))?;
        let class_token = record.event.class_token();
        let room = self.has_stream_room();
        let Some(slot) = self.instances.get_mut(iid) else {
            let detached = InputError::ViewerUnavailable(
                lattice_deck_bridge::ViewerUnavailable::ViewerNotReady,
            );
            return Err(self.refuse(model, iid, &record.key, detached, Some(class_token)));
        };
        let intents = match slot.bridge.handle_input(&record) {
            Ok(intents) => intents,
            Err(error) => {
                return Err(self.refuse(model, iid, &record.key, error, Some(class_token)));
            }
        };
        let (mut queued, mut refused) = (0, 0);
        for intent in intents {
            let open = || room.then(|| open_intent_channel(RpcConn::new(self.rpc.conn().clone())));
            match slot.queue.push(intent, open) {
                Ok(task) => {
                    queued += 1;
                    self.tasks.extend(task);
                }
                Err(intent) => {
                    refused += 1;
                    // The instance is in the directory, so recording succeeds.
                    drop(model.record_refusal(
                        &self.worker,
                        iid,
                        INTENT_QUEUE_FULL,
                        &intent_label(&intent),
                    ));
                }
            }
        }
        Ok(InputOutcome::Viewer { queued, refused })
    }

    /// Whether one more channel stays within the stream budget (WH-121):
    /// opening one past the transport's limit would wait without a word.
    fn has_stream_room(&self) -> bool {
        let intents = self.instances.values();
        let intents = intents.filter(|slot| slot.queue.has_channel()).count();
        PLATFORM_STREAMS + self.instances.len() + intents < DECK_CHANNEL_STREAMS_MAX
    }

    fn refuse(
        &mut self,
        model: &mut DeckModel,
        iid: &InstanceId,
        label: &str,
        error: InputError,
        class_token: Option<&'static str>,
    ) -> SessionInputError {
        // A refusal of an instance absent from the directory has no notice.
        drop(match class_token {
            Some(class_token) => {
                model.record_input_refusal(&self.worker, iid, error.code(), label, class_token)
            }
            None => model.record_refusal(&self.worker, iid, error.code(), label),
        });
        SessionInputError::Viewer(error)
    }
}
