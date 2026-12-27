package retail

// ParityAtOnce makes the e-mails part of the request that causes them, so that a recording can tell them apart.
func (n *Notifier) ParityAtOnce() { n.wait = true }
