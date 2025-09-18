package collector

import (
	"context"

	"github.com/netdiag/modem-collector/internal/config"
	"github.com/netdiag/modem-collector/internal/metrics"
)

// Collector interface for all modem types
type Collector interface {
	Collect(ctx context.Context) error
	GetType() string
}

// BaseCollector provides common functionality
type BaseCollector struct {
	Config  *config.Config
	Metrics *metrics.Registry
}

func NewGenericCollector(cfg *config.Config, metrics *metrics.Registry) Collector {
	return &GenericCollector{
		BaseCollector: BaseCollector{
			Config:  cfg,
			Metrics: metrics,
		},
	}
}

// GenericCollector implements basic collection for unknown modem types
type GenericCollector struct {
	BaseCollector
}

func (c *GenericCollector) Collect(ctx context.Context) error {
	// Generic collection logic would go here
	// For now, just update the poll time
	c.Metrics.LastPollTime.SetToCurrentTime()
	return nil
}

func (c *GenericCollector) GetType() string {
	return "generic"
}