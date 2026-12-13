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

use panda_core::custom::{self, Custom, Write};
use panda_core::device::DriveInfo;
use panda_core::kernel;
use panda_core::job::{self, Inputs};
use panda_core::model::JobKind;
use panda_core::session::Message;
use panda_core::settings::{AppState, Preferences};

/// How many reports may queue up in front of the interface.
const QUEUE: usize = 64;

/// What the worker thread is about to do.
///
/// Two shapes rather than one: a drive job goes through [`job`], which plans
/// against a device, while 自定义 mounts an image that is already on disk and
/// has no device to plan against. Both report progress the same way, which is
/// the only thing the interface above this really cares about.
enum Work {
    Job(job::Request),
    Custom(Box<Write>, Box<Custom>),
    /// 下载内核：一个地址，一个落点。
    Fetch(String, std::path::PathBuf),
}

/// Runs `kind` on a worker thread and reports it as a stream of session
/// messages.
pub fn run(
    kind: JobKind,
    preferences: Preferences,
    state: AppState,
    device: Option<DriveInfo>,
    custom: Custom,
) -> Task<Message> {
    Task::stream(iced::stream::channel(QUEUE, move |mut output| async move {
        let inputs = Inputs {
            preferences: &preferences,
            state: &state,
            device: device.as_ref(),
        };

        // Planning is a pure function and fails fast, so an unplugged drive or a
        // missing payload is reported before a single byte is written.
        let work = if kind == JobKind::FetchKernel {
            match kernel::blocker() {
                Some(failure) => {
                    let _ = output
                        .send(Message::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        })
                        .await;
                    return;
                }
                None => Work::Fetch(
                    kernel::source().unwrap_or_default(),
                    kernel::target(),
                ),
            }
        } else if kind == JobKind::Customize {
            let write = Write::bundled(kernel::write_path());
            match custom::blocker(&write) {
                Some(failure) => {
                    let _ = output
                        .send(Message::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        })
                        .await;
                    return;
                }
                None => Work::Custom(Box::new(write), Box::new(custom)),
            }
        } else {
            match job::build(kind, &inputs) {
                Ok(request) => Work::Job(request),
                Err(failure) => {
                    let _ = output
                        .send(Message::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        })
                        .await;
                    return;
                }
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

                match &work {
                    Work::Job(request) => job::execute(request, &mut report),
                    Work::Custom(write, custom) => custom::write(write, custom, &mut report),
                    Work::Fetch(url, target) => kernel::fetch(url, target, &mut report),
                }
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
