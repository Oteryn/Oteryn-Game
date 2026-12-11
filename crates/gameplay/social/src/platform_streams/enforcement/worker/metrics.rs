use super::ChannelStore;

impl ChannelStore {
    /// Observe slots used by the bounded queue without retaining a sender.
    pub fn queue_depth_probe(&self) -> impl Fn() -> usize + Send + 'static {
        let weak = self.sender.downgrade();
        move || {
            weak.upgrade()
                .map_or(0, |sender| sender.max_capacity() - sender.capacity())
        }
    }
}
