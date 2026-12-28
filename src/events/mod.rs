//! Application events. [`ExampleEvent`] only shows the form of one.

use laravel::event::Event;

#[derive(Event)]
pub struct ExampleEvent {
    pub id: u64,
}
