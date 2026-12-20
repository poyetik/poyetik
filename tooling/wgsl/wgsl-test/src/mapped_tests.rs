//! Tests of the answer of a mapping: waited for, its error, and none to come.

use std::sync::mpsc;
use std::thread;

use super::Mapped;

#[test]
fn waits_for_an_answer_given_by_another_thread() {
    // The waiter says it starts before it waits, so the answer likely comes while it waits,
    // not surely: the channel keeps an answer sent first.
    let (sender, receiver) = mpsc::channel();
    let (started, starting) = mpsc::channel();
    thread::scope(|scope| {
        let waiter = scope.spawn(move || {
            started.send(()).expect("told");
            Mapped(receiver).wait().map_err(|error| error.to_string())
        });
        starting.recv().expect("the waiter runs");
        sender.send(Ok(())).expect("an answer");
        assert_eq!(waiter.join().expect("no panic"), Ok(()), "the answer");
    });
}

#[test]
fn gives_the_mapping_s_error() {
    let (sender, receiver) = mpsc::channel();
    sender.send(Err(wgpu::BufferAsyncError)).expect("an answer");
    assert_eq!(
        Mapped(receiver).wait().map_err(|error| error.to_string()),
        Err("Error occurred when trying to async map a buffer".to_owned()),
        "the error, in wgpu's words"
    );
}

#[test]
fn an_answer_that_will_never_come_is_an_error() {
    let (sender, receiver) = mpsc::channel();
    drop(sender);
    assert_eq!(
        Mapped(receiver).wait().map_err(|error| error.to_string()),
        Err("receiving on a closed channel".to_owned()),
        "the callback dropped, in the standard library's words"
    );
}

#[test]
fn is_answered_once_its_submission_is_waited_for() {
    // What `Mapped::wait` rests on, read in wgpu 30.0.2's source and held here at every
    // update: the copy's callback is fired by the time a wait for the copy returns.
    let (device, raw) = crate::tests::opened();
    let queue = crate::queue::Queue::new(raw, crate::queue::polled);
    let source = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ.union(wgpu::BufferUsages::COPY_DST),
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_buffer(&source, 0, &readback, 0, 4);
    let index = queue.submit(encoder.finish()).expect("its turn");
    let mapped = Mapped::reading(&readback);
    assert_eq!(
        queue.wait(&device, &index, crate::queue::WAIT_SLICES),
        Ok(()),
        "the copy finished"
    );
    #[expect(
        clippy::disallowed_methods,
        reason = "the answer already there after the wait is the property tested"
    )]
    let answer = mapped.0.try_recv();
    assert!(
        matches!(answer, Ok(Ok(()))),
        "answered, mapped, by the time the wait returned: {answer:?}"
    );
}
