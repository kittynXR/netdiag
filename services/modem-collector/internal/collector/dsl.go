package collector

import (
	"context"

	"github.com/netdiag/modem-collector/internal/config"
	"github.com/netdiag/modem-collector/internal/metrics"
)

// DSLCollector collects metrics from DSL modems
type DSLCollector struct {
	BaseCollector
}

func NewDSLCollector(cfg *config.Config, metrics *metrics.Registry) Collector {
	return &DSLCollector{
		BaseCollector: BaseCollector{
			Config:  cfg,
			Metrics: metrics,
		},
	}
}

func (c *DSLCollector) Collect(ctx context.Context) error {
	// DSL-specific collection would be implemented here
	// This would typically involve:
	// - SNR margin
	// - Line attenuation
	// - Attainable vs actual rates
	// - CRC/ES/SES errors

	c.Metrics.LastPollTime.SetToCurrentTime()
	return nil
}

func (c *DSLCollector) GetType() string {
	return "dsl"
}