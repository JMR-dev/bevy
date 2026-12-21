//! Unit tests for the two-call enumeration helper.

use ash::vk;

use crate::error::VulkanError;
use crate::two_call::enumerate;

#[test]
fn fills_what_the_count_asks_for() {
    let source = [3_u32, 5, 8];
    let listed = enumerate("vkList", |count, items: *mut u32| {
        if items.is_null() {
            *count = 3;
        } else {
            let filled = (*count as usize).min(source.len());
            // SAFETY: the helper sized the array to `*count`.
            unsafe { core::ptr::copy_nonoverlapping(source.as_ptr(), items, filled) };
            *count = filled as u32;
        }
        vk::Result::SUCCESS
    });
    assert_eq!(listed.unwrap(), source);
}

#[test]
fn asks_again_when_the_list_grows() {
    let mut calls = 0;
    let listed = enumerate("vkList", |count, items: *mut u32| {
        calls += 1;
        match (items.is_null(), calls) {
            (true, 1) => *count = 1,
            (false, 2) => return vk::Result::INCOMPLETE,
            (true, _) => *count = 2,
            (false, _) => *count = 0,
        }
        vk::Result::SUCCESS
    });
    assert_eq!(listed.unwrap(), Vec::<u32>::new());
    assert_eq!(calls, 4);
}

#[test]
fn gives_up_after_a_bounded_number_of_tries() {
    let mut calls = 0;
    let listed = enumerate("vkList", |count, items: *mut u32| {
        calls += 1;
        *count = 1;
        if items.is_null() {
            vk::Result::SUCCESS
        } else {
            vk::Result::INCOMPLETE
        }
    });
    assert!(matches!(
        listed,
        Err(VulkanError::Call {
            call: "vkList",
            result: vk::Result::INCOMPLETE
        })
    ));
    assert_eq!(calls, 8);
}

#[test]
fn reports_a_failed_call() {
    let listed = enumerate("vkList", |_, _: *mut u32| {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY
    });
    assert!(matches!(
        listed,
        Err(VulkanError::Call {
            call: "vkList",
            result: vk::Result::ERROR_OUT_OF_HOST_MEMORY
        })
    ));
}
