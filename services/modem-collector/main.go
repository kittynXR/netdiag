package main

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/gorilla/mux"
	"github.com/prometheus/client_golang/prometheus"
	"github.com/prometheus/client_golang/prometheus/promhttp"
	log "github.com/sirupsen/logrus"
	"github.com/spf13/viper"

	"github.com/netdiag/modem-collector/internal/collector"
	"github.com/netdiag/modem-collector/internal/config"
	"github.com/netdiag/modem-collector/internal/metrics"
)

func main() {
	// Initialize logging
	log.SetFormatter(&log.JSONFormatter{})
	log.SetLevel(log.InfoLevel)

	// Load configuration
	cfg, err := config.Load()
	if err != nil {
		log.Fatalf("Failed to load configuration: %v", err)
	}

	// Set log level from config
	if level, err := log.ParseLevel(cfg.LogLevel); err == nil {
		log.SetLevel(level)
	}

	log.WithFields(log.Fields{
		"deployment": cfg.Deployment.Name,
		"modem_type": cfg.Devices.LastMile.Type,
	}).Info("Starting modem-collector service")

	// Initialize metrics
	metricsRegistry := metrics.NewRegistry()
	prometheus.MustRegister(metricsRegistry.GetCollectors()...)

	// Create collector based on modem type
	var modemCollector collector.Collector
	switch cfg.Devices.LastMile.Type {
	case "docsis":
		modemCollector = collector.NewDOCSISCollector(cfg, metricsRegistry)
	case "gpon":
		modemCollector = collector.NewGPONCollector(cfg, metricsRegistry)
	case "dsl":
		modemCollector = collector.NewDSLCollector(cfg, metricsRegistry)
	default:
		log.Warnf("Unknown modem type: %s, using generic collector", cfg.Devices.LastMile.Type)
		modemCollector = collector.NewGenericCollector(cfg, metricsRegistry)
	}

	// Start collection loop
	ctx, cancel := context.WithCancel(context.Background())
	go func() {
		ticker := time.NewTicker(cfg.Devices.LastMile.PollInterval)
		defer ticker.Stop()

		// Initial collection
		if err := modemCollector.Collect(ctx); err != nil {
			log.WithError(err).Error("Initial collection failed")
		}

		for {
			select {
			case <-ticker.C:
				if err := modemCollector.Collect(ctx); err != nil {
					log.WithError(err).Error("Collection failed")
					metricsRegistry.IncrementErrors("collect_failed")
				}
			case <-ctx.Done():
				return
			}
		}
	}()

	// Setup HTTP server
	router := mux.NewRouter()

	// Health check endpoint
	router.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusOK)
		fmt.Fprintf(w, `{"status":"healthy","modem_type":"%s"}`, cfg.Devices.LastMile.Type)
	})

	// Metrics endpoint
	router.Handle("/metrics", promhttp.Handler())

	// Force poll endpoint
	router.HandleFunc("/poll", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			w.WriteHeader(http.StatusMethodNotAllowed)
			return
		}

		go func() {
			if err := modemCollector.Collect(ctx); err != nil {
				log.WithError(err).Error("Manual poll failed")
			}
		}()

		w.WriteHeader(http.StatusAccepted)
		fmt.Fprintln(w, "Poll initiated")
	})

	// Start HTTP server
	srv := &http.Server{
		Addr:         cfg.MetricsAddr,
		Handler:      router,
		ReadTimeout:  10 * time.Second,
		WriteTimeout: 10 * time.Second,
		IdleTimeout:  60 * time.Second,
	}

	go func() {
		log.Infof("Starting metrics server on %s", cfg.MetricsAddr)
		if err := srv.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			log.Fatalf("Failed to start server: %v", err)
		}
	}()

	// Wait for shutdown signal
	sigChan := make(chan os.Signal, 1)
	signal.Notify(sigChan, os.Interrupt, syscall.SIGTERM)
	<-sigChan

	log.Info("Shutting down modem-collector")

	// Cancel context to stop collection
	cancel()

	// Shutdown HTTP server
	shutdownCtx, shutdownCancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer shutdownCancel()

	if err := srv.Shutdown(shutdownCtx); err != nil {
		log.WithError(err).Error("Server shutdown error")
	}

	log.Info("modem-collector shutdown complete")
}