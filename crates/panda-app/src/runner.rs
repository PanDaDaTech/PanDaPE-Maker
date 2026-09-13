//! Running a job without blocking the interface thread.
//!
//! A job is a stream of session messages, not a single result: the progress bar
//! needs the captions as they happen. `Task::stream` is what makes that fit the
//! normal update loop — the engine reports from a worker thread, the stream
//! forwards every report, and the last message it produces is the outcome.

use std::thread;

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use iced::Task;

use panda_core::device::DriveInfo;
use panda_core::job::{self, Inputs};
use panda_core::model::JobKind;
use panda_core::session::Message;
use panda_core::settings::{AppState, Preferences};

/// How many reports may queue up in front of the interface.
const QUEUE: usize = 64;

/// Runs `kind` on a worker thread and reports it as a stream of session
/// messages.
pub fn run(
    kind: JobKind,
    preferences: Preferences,
    state: AppState,
    device: Option<DriveInfo>,
) -> Task<Message> {
    Task::stream(iced::stream::channel(QUEUE, move |mut output| async move {
        let inputs = Inputs {
            preferences: &preferences,
            state: &state,
            device: device.as_ref(),
        };

        // Planning is a pure function and fails fast, so an unplugged drive or a
        // missing payload is reported before a single byte is written.
        let request = match job::build(kind, &inputs) {
            Ok(request) => request,
            Err(failure) => {
                let _ = output
                    .send(Message::Failed {
                        code: failure.code(),
                        win32: failure.context.win32,
                    })
                    .await;
                return;
            }
        };

        let (sender, mut receiver) = mpsc::channel::<Message>(QUEUE);

        thread::spawn(move || {
            let mut sender = sender;

            let outcome = {
                let mut report = |progress: job::Progress| {
                    let message = Message::Progress {
                        percent: progress.percent,
                        remaining: progress.caption,
                    };

                    // A progress report is ready to hand over unless the queue
                    // is full, and waiting here is exactly the back-pressure we
                    // want: the engine never outruns the interface by more than
                    // one queue's worth of reports.
                    let _ = iced::futures::executor::block_on(sender.send(message));
                };

                job::execute(&request, &mut report)
            };

            let message = match outcome {
                Ok(()) => Message::Succeeded,
                Err(failure) => Message::Failed {
                    code: failure.code(),
                    win32: failure.context.win32,
                },
            };

            let _ = iced::futures::executor::block_on(sender.send(message));
            // Dropping the sender closes the channel, which is how the other
            // side learns the job is over.
        });

        while let Some(message) = receiver.next().await {
            if output.send(message).await.is_err() {
                return;
            }
        }
    }))
}
