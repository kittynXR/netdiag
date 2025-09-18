package collector

import (
	"context"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/PuerkitoBio/goquery"
	log "github.com/sirupsen/logrus"

	"github.com/netdiag/modem-collector/internal/config"
	"github.com/netdiag/modem-collector/internal/metrics"
)

// DOCSISCollector collects metrics from DOCSIS cable modems
type DOCSISCollector struct {
	BaseCollector
	httpClient *http.Client
}

func NewDOCSISCollector(cfg *config.Config, metrics *metrics.Registry) Collector {
	return &DOCSISCollector{
		BaseCollector: BaseCollector{
			Config:  cfg,
			Metrics: metrics,
		},
		httpClient: &http.Client{
			Timeout: 10 * time.Second,
		},
	}
}

func (c *DOCSISCollector) Collect(ctx context.Context) error {
	start := time.Now()
	defer func() {
		c.Metrics.PollDuration.Observe(time.Since(start).Seconds())
		c.Metrics.LastPollTime.SetToCurrentTime()
	}()

	log.Debug("Starting DOCSIS collection")

	// Fetch modem status page
	statusURL := c.Config.Devices.LastMile.Access.URL
	if c.Config.Devices.LastMile.MetricsPath != "" {
		statusURL = strings.TrimSuffix(statusURL, "/") + "/" + strings.TrimPrefix(c.Config.Devices.LastMile.MetricsPath, "/")
	}

	req, err := http.NewRequestWithContext(ctx, "GET", statusURL, nil)
	if err != nil {
		c.Metrics.IncrementErrors("request_create")
		return fmt.Errorf("failed to create request: %w", err)
	}

	// Add authentication if configured
	if c.Config.Devices.LastMile.Access.Auth.Username != "" {
		password := c.Config.Secrets[c.Config.Devices.LastMile.Access.Auth.SecretRef]
		req.SetBasicAuth(c.Config.Devices.LastMile.Access.Auth.Username, password)
	}

	resp, err := c.httpClient.Do(req)
	if err != nil {
		c.Metrics.IncrementErrors("http_request")
		return fmt.Errorf("failed to fetch modem status: %w", err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		c.Metrics.IncrementErrors("http_status")
		return fmt.Errorf("unexpected status code: %d", resp.StatusCode)
	}

	// Parse HTML
	doc, err := goquery.NewDocumentFromReader(resp.Body)
	if err != nil {
		c.Metrics.IncrementErrors("html_parse")
		return fmt.Errorf("failed to parse HTML: %w", err)
	}

	// Extract metrics based on common DOCSIS modem layouts
	// This is a simplified example - real implementation would handle various modem models
	c.parseDownstreamChannels(doc)
	c.parseUpstreamChannels(doc)
	c.parseEventLog(doc)
	c.parseConnectionStatus(doc)

	log.Debug("DOCSIS collection completed")
	return nil
}

func (c *DOCSISCollector) parseDownstreamChannels(doc *goquery.Document) {
	// Look for downstream channel table
	// This would need to be customized for specific modem models
	doc.Find("table").Each(func(i int, table *goquery.Selection) {
		// Check if this is the downstream table
		if strings.Contains(table.Text(), "Downstream") {
			table.Find("tr").Each(func(j int, row *goquery.Selection) {
				cells := row.Find("td")
				if cells.Length() >= 6 {
					channel := cells.Eq(0).Text()
					frequency := cells.Eq(1).Text()
					power := parseFloat(cells.Eq(2).Text())
					snr := parseFloat(cells.Eq(3).Text())
					correctable := parseFloat(cells.Eq(4).Text())
					uncorrectable := parseFloat(cells.Eq(5).Text())

					if channel != "" && channel != "Channel" {
						c.Metrics.DownstreamPower.WithLabelValues(channel, frequency).Set(power)
						c.Metrics.DownstreamSNR.WithLabelValues(channel, frequency).Set(snr)

						// For counters, we need to track the delta
						// In a real implementation, we'd store previous values
						if correctable > 0 {
							c.Metrics.Correctable.WithLabelValues(channel, "downstream").Add(correctable)
						}
						if uncorrectable > 0 {
							c.Metrics.Uncorrectable.WithLabelValues(channel, "downstream").Add(uncorrectable)
						}
					}
				}
			})
		}
	})
}

func (c *DOCSISCollector) parseUpstreamChannels(doc *goquery.Document) {
	// Similar parsing for upstream channels
	doc.Find("table").Each(func(i int, table *goquery.Selection) {
		if strings.Contains(table.Text(), "Upstream") {
			table.Find("tr").Each(func(j int, row *goquery.Selection) {
				cells := row.Find("td")
				if cells.Length() >= 4 {
					channel := cells.Eq(0).Text()
					frequency := cells.Eq(1).Text()
					power := parseFloat(cells.Eq(2).Text())

					if channel != "" && channel != "Channel" {
						c.Metrics.UpstreamPower.WithLabelValues(channel, frequency).Set(power)
					}
				}
			})
		}
	})
}

func (c *DOCSISCollector) parseEventLog(doc *goquery.Document) {
	// Parse event log for T3/T4 timeouts
	doc.Find("table").Each(func(i int, table *goquery.Selection) {
		if strings.Contains(table.Text(), "Event") || strings.Contains(table.Text(), "Log") {
			table.Find("tr").Each(func(j int, row *goquery.Selection) {
				text := row.Text()
				if strings.Contains(text, "T3") && strings.Contains(text, "timeout") {
					c.Metrics.T3Timeouts.Inc()
				}
				if strings.Contains(text, "T4") && strings.Contains(text, "timeout") {
					c.Metrics.T4Timeouts.Inc()
				}
				if strings.Contains(text, "Partial Service") {
					c.Metrics.PartialService.Set(1)
				}
			})
		}
	})
}

func (c *DOCSISCollector) parseConnectionStatus(doc *goquery.Document) {
	// Look for connection status
	connected := false
	doc.Find("td, span").Each(func(i int, elem *goquery.Selection) {
		text := strings.ToLower(elem.Text())
		if strings.Contains(text, "operational") || strings.Contains(text, "connected") {
			connected = true
		}
	})

	if connected {
		c.Metrics.ConnectionStatus.Set(1)
	} else {
		c.Metrics.ConnectionStatus.Set(0)
	}
}

func (c *DOCSISCollector) GetType() string {
	return "docsis"
}

// Helper function to parse float values from strings
func parseFloat(s string) float64 {
	// Remove common suffixes
	s = strings.TrimSpace(s)
	s = strings.TrimSuffix(s, "dBmV")
	s = strings.TrimSuffix(s, "dB")
	s = strings.TrimSuffix(s, "MHz")
	s = strings.TrimSpace(s)

	val, err := strconv.ParseFloat(s, 64)
	if err != nil {
		return 0
	}
	return val
}