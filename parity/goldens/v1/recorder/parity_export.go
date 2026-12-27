package content

// NewWithStore builds the content service over a hand-written store, for the
// golden recorder in internal/server.
func NewWithStore(store contentStore) *Service { return newService(store) }
