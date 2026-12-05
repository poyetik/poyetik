//! The decision a fence makes from its command buffers' statuses, with no GPU: a command buffer
//! that ended with an error is never counted as completed, and loses the device.

use objc2_metal::MTLCommandBufferStatus;

use super::{latest, settled, Settled};

#[test]
fn only_a_completed_command_buffer_counts_as_completed() {
    assert_eq!(settled(MTLCommandBufferStatus::Completed), Settled::Completed);
    assert_eq!(settled(MTLCommandBufferStatus::Error), Settled::Failed);
    for status in [
        MTLCommandBufferStatus::NotEnqueued,
        MTLCommandBufferStatus::Enqueued,
        MTLCommandBufferStatus::Committed,
        MTLCommandBufferStatus::Scheduled,
    ] {
        assert_eq!(settled(status), Settled::Pending, "{status:?}");
    }
}

#[test]
fn the_latest_value_rises_with_completed_command_buffers_only() {
    assert_eq!(latest(3, false, []), Ok(3), "nothing pending");
    assert_eq!(
        latest(
            3,
            false,
            [
                (4, MTLCommandBufferStatus::Completed),
                (5, MTLCommandBufferStatus::Scheduled),
            ]
        ),
        Ok(4),
        "a completed one raises it, a running one does not"
    );
}

#[test]
fn a_command_buffer_that_ended_with_an_error_loses_the_device() {
    assert_eq!(
        latest(
            3,
            false,
            [
                (4, MTLCommandBufferStatus::Completed),
                (5, MTLCommandBufferStatus::Error),
                (6, MTLCommandBufferStatus::Completed),
            ]
        ),
        Err(crate::DeviceError::Lost),
        "an error is never counted as completed"
    );
}

#[test]
fn a_fence_once_lost_stays_lost() {
    assert_eq!(
        latest(3, true, [(4, MTLCommandBufferStatus::Completed)]),
        Err(crate::DeviceError::Lost),
        "even when every command buffer still pending completed"
    );
}
