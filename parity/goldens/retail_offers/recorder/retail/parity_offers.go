package retail

import (
	"context"
	"strings"
)

// ParityPhotos makes an offer take the photos of its hotels from read instead of the network.
func (o *Offers) ParityPhotos(read func(url string) ([]byte, bool)) {
	o.image = func(_ context.Context, url string) (Logo, bool) {
		if !strings.HasPrefix(url, "https://") {
			return Logo{}, false
		}
		file, ok := read(url)
		if !ok {
			return Logo{}, false
		}
		return normaliseOfferImage(file)
	}
}
