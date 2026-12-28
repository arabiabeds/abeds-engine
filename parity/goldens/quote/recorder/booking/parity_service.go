package booking

import (
	"abeds/internal/config"
	"abeds/internal/db"
	"abeds/internal/search"
)

// NewParityService is NewService over a search service that exists.
func NewParityService(cfg *config.Config, repo *db.Repository, searches *search.Service) *Service {
	return newService(cfg, repo, nil, searches)
}
