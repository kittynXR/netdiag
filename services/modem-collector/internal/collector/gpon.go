package collector

import (
	"context"

	"github.com/netdiag/modem-collector/internal/config"
	"github.com/netdiag/modem-collector/internal/metrics"
)

// GPONCollector collects metrics from GPON/Fiber ONT devices
type GPONCollector struct {
	BaseCollector
}

func NewGPONCollector(cfg *config.Config, metrics *metrics.Registry) Collector {
	return &GPONCollector{
		BaseCollector: BaseCollector{
			Config:  cfg,
			Metrics: metrics,
		},
	}
}

func (c *GPONCollector) Collect(ctx context.Context) error {
	// GPON-specific collection would be implemented here
	// This would typically involve:
	// - Optical power levels (Rx/Tx in dBm)
	// - Temperature and voltage
	// - LOS/LOF events
	// - FEC error counters

	c.Metrics.LastPollTime.SetToCurrentTime()
	return nil
}

func (c *GPONCollector) GetType() string {
	return "gpon"
}