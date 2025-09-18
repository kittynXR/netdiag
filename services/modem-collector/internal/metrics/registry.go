package metrics

import (
	"github.com/prometheus/client_golang/prometheus"
)

type Registry struct {
	// DOCSIS metrics
	DownstreamPower     *prometheus.GaugeVec
	DownstreamSNR       *prometheus.GaugeVec
	UpstreamPower       *prometheus.GaugeVec
	UpstreamSNR         *prometheus.GaugeVec
	Correctable         *prometheus.CounterVec
	Uncorrectable       *prometheus.CounterVec
	T3Timeouts          prometheus.Counter
	T4Timeouts          prometheus.Counter
	PartialService      prometheus.Gauge

	// GPON/Fiber metrics
	OpticalPowerRx      prometheus.Gauge
	OpticalPowerTx      prometheus.Gauge
	Temperature         prometheus.Gauge
	Voltage             prometheus.Gauge
	LOSEvents           prometheus.Counter
	LOFEvents           prometheus.Counter
	FECErrors           prometheus.Counter

	// DSL metrics
	AttainableRate      *prometheus.GaugeVec
	ActualRate          *prometheus.GaugeVec
	SNRMargin           *prometheus.GaugeVec
	Attenuation         *prometheus.GaugeVec
	CRCErrors           *prometheus.CounterVec
	ESErrors            *prometheus.CounterVec
	SESErrors           *prometheus.CounterVec

	// General metrics
	LastPollTime        prometheus.Gauge
	PollDuration        prometheus.Histogram
	PollErrors          *prometheus.CounterVec
	ModemUptime         prometheus.Gauge
	ConnectionStatus    prometheus.Gauge
}

func NewRegistry() *Registry {
	return &Registry{
		// DOCSIS metrics
		DownstreamPower: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_downstream_power_dbmv",
				Help: "Downstream channel power level in dBmV",
			},
			[]string{"channel", "frequency"},
		),
		DownstreamSNR: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_downstream_snr_db",
				Help: "Downstream channel SNR in dB",
			},
			[]string{"channel", "frequency"},
		),
		UpstreamPower: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_upstream_power_dbmv",
				Help: "Upstream channel power level in dBmV",
			},
			[]string{"channel", "frequency"},
		),
		UpstreamSNR: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_upstream_snr_db",
				Help: "Upstream channel SNR in dB",
			},
			[]string{"channel"},
		),
		Correctable: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_correctable_errors_total",
				Help: "Total correctable codeword errors",
			},
			[]string{"channel", "direction"},
		),
		Uncorrectable: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_uncorrectable_errors_total",
				Help: "Total uncorrectable codeword errors",
			},
			[]string{"channel", "direction"},
		),
		T3Timeouts: prometheus.NewCounter(
			prometheus.CounterOpts{
				Name: "netdiag_modem_t3_timeouts_total",
				Help: "Total T3 timeout events",
			},
		),
		T4Timeouts: prometheus.NewCounter(
			prometheus.CounterOpts{
				Name: "netdiag_modem_t4_timeouts_total",
				Help: "Total T4 timeout events",
			},
		),
		PartialService: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_partial_service",
				Help: "Modem is in partial service mode (1=yes, 0=no)",
			},
		),

		// GPON/Fiber metrics
		OpticalPowerRx: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_optical_power_rx_dbm",
				Help: "Optical receive power in dBm",
			},
		),
		OpticalPowerTx: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_optical_power_tx_dbm",
				Help: "Optical transmit power in dBm",
			},
		),
		Temperature: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_temperature_celsius",
				Help: "Module temperature in Celsius",
			},
		),
		Voltage: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_voltage",
				Help: "Module voltage",
			},
		),
		LOSEvents: prometheus.NewCounter(
			prometheus.CounterOpts{
				Name: "netdiag_modem_los_events_total",
				Help: "Total Loss of Signal events",
			},
		),
		LOFEvents: prometheus.NewCounter(
			prometheus.CounterOpts{
				Name: "netdiag_modem_lof_events_total",
				Help: "Total Loss of Frame events",
			},
		),
		FECErrors: prometheus.NewCounter(
			prometheus.CounterOpts{
				Name: "netdiag_modem_fec_errors_total",
				Help: "Total FEC errors",
			},
		),

		// DSL metrics
		AttainableRate: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_attainable_rate_kbps",
				Help: "Attainable line rate in kbps",
			},
			[]string{"direction"},
		),
		ActualRate: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_actual_rate_kbps",
				Help: "Actual line rate in kbps",
			},
			[]string{"direction"},
		),
		SNRMargin: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_snr_margin_db",
				Help: "SNR margin in dB",
			},
			[]string{"direction"},
		),
		Attenuation: prometheus.NewGaugeVec(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_attenuation_db",
				Help: "Line attenuation in dB",
			},
			[]string{"direction"},
		),
		CRCErrors: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_crc_errors_total",
				Help: "Total CRC errors",
			},
			[]string{"direction"},
		),
		ESErrors: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_es_errors_total",
				Help: "Total Errored Seconds",
			},
			[]string{"direction"},
		),
		SESErrors: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_ses_errors_total",
				Help: "Total Severely Errored Seconds",
			},
			[]string{"direction"},
		),

		// General metrics
		LastPollTime: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_last_poll_timestamp",
				Help: "Timestamp of last successful poll",
			},
		),
		PollDuration: prometheus.NewHistogram(
			prometheus.HistogramOpts{
				Name:    "netdiag_modem_poll_duration_seconds",
				Help:    "Time taken to poll modem",
				Buckets: prometheus.DefBuckets,
			},
		),
		PollErrors: prometheus.NewCounterVec(
			prometheus.CounterOpts{
				Name: "netdiag_modem_poll_errors_total",
				Help: "Total poll errors by type",
			},
			[]string{"error_type"},
		),
		ModemUptime: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_uptime_seconds",
				Help: "Modem uptime in seconds",
			},
		),
		ConnectionStatus: prometheus.NewGauge(
			prometheus.GaugeOpts{
				Name: "netdiag_modem_connection_status",
				Help: "Connection status (1=connected, 0=disconnected)",
			},
		),
	}
}

func (r *Registry) GetCollectors() []prometheus.Collector {
	return []prometheus.Collector{
		r.DownstreamPower,
		r.DownstreamSNR,
		r.UpstreamPower,
		r.UpstreamSNR,
		r.Correctable,
		r.Uncorrectable,
		r.T3Timeouts,
		r.T4Timeouts,
		r.PartialService,
		r.OpticalPowerRx,
		r.OpticalPowerTx,
		r.Temperature,
		r.Voltage,
		r.LOSEvents,
		r.LOFEvents,
		r.FECErrors,
		r.AttainableRate,
		r.ActualRate,
		r.SNRMargin,
		r.Attenuation,
		r.CRCErrors,
		r.ESErrors,
		r.SESErrors,
		r.LastPollTime,
		r.PollDuration,
		r.PollErrors,
		r.ModemUptime,
		r.ConnectionStatus,
	}
}

func (r *Registry) IncrementErrors(errorType string) {
	r.PollErrors.WithLabelValues(errorType).Inc()
}