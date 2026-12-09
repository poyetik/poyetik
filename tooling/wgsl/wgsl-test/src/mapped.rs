//! The answer of a buffer's mapping, which can only be waited for.

use std::sync::mpsc;

#[cfg(test)]
#[path = "mapped_tests.rs"]
mod tests;

/// The answer a mapping's callback gives, on whatever thread wgpu fires it.
///
/// It is waited for, never taken as there, a defence kept against a wgpu that would fire
/// callbacks later than it does today: the race it first answered, another thread's poll
/// firing this mapping's callback after this thread's poll returned, the queue's turns now
/// exclude, every poll and submission running whole in one ([`Mapped::wait`] says why the
/// answer is there once its submission is waited for). A type of its own, whose channel
/// nothing else reaches, so that no caller can ask whether the answer is already there.
#[derive(Debug)]
pub(crate) struct Mapped(mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>);

impl Mapped {
    /// Maps the whole of `buffer` for reading.
    pub(crate) fn reading(buffer: &wgpu::Buffer) -> Self {
        let (sender, receiver) = mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |outcome| {
            drop(sender.send(outcome));
        });
        Self(receiver)
    }

    /// The mapping's answer, waited for: wgpu calls every callback once its device has been
    /// polled, even in case of error, and one it drops is an error here.
    ///
    /// The wait never blocks once the mapping's submission is waited for: wgpu 30.0.2 fires
    /// a callback inside the call that finds it done, `wgpu-core`'s `device_poll` and the
    /// maintenance `Queue::submit` runs (read in its source), each run whole in a turn of the
    /// queue, so a wait for the submission that returned has fired it; a test holds it on a
    /// real device at every wgpu update, a [`Poll`](crate::queue::Poll) in place of wgpu's
    /// promising it polls.
    ///
    /// # Errors
    ///
    /// Returns why the buffer could not be mapped, or that no answer will come.
    pub(crate) fn wait(self) -> Result<(), Box<dyn core::error::Error>> {
        Ok(self.0.recv()??)
    }
}
