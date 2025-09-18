package config

import (
	"fmt"
	"os"
	"time"

	"github.com/spf13/viper"
)

type Config struct {
	Deployment  Deployment     `mapstructure:"deployment"`
	Devices     Devices        `mapstructure:"devices"`
	LogLevel    string         `mapstructure:"log_level"`
	MetricsAddr string         `mapstructure:"metrics_addr"`
	Secrets     map[string]string
}

type Deployment struct {
	Name     string `mapstructure:"name"`
	Timezone string `mapstructure:"timezone"`
}

type Devices struct {
	LastMile LastMileDevice `mapstructure:"last_mile"`
}

type LastMileDevice struct {
	Type         string        `mapstructure:"type"`
	Name         string        `mapstructure:"name"`
	Access       DeviceAccess  `mapstructure:"access"`
	PollInterval time.Duration `mapstructure:"poll_interval"`
	MetricsPath  string        `mapstructure:"metrics_path"`
	EventLogPath string        `mapstructure:"event_log_path"`
}

type DeviceAccess struct {
	Method string     `mapstructure:"method"`
	URL    string     `mapstructure:"url"`
	Auth   DeviceAuth `mapstructure:"auth"`
}

type DeviceAuth struct {
	Username  string `mapstructure:"username"`
	SecretRef string `mapstructure:"secret_ref"`
}

func Load() (*Config, error) {
	viper.SetConfigName("config")
	viper.SetConfigType("yaml")
	viper.AddConfigPath("/etc/netdiag")
	viper.AddConfigPath(".")

	// Environment variable overrides
	viper.SetEnvPrefix("NETDIAG")
	viper.AutomaticEnv()

	// Defaults
	viper.SetDefault("log_level", "info")
	viper.SetDefault("metrics_addr", "0.0.0.0:9005")

	if err := viper.ReadInConfig(); err != nil {
		return nil, fmt.Errorf("failed to read config: %w", err)
	}

	var cfg Config
	if err := viper.Unmarshal(&cfg); err != nil {
		return nil, fmt.Errorf("failed to unmarshal config: %w", err)
	}

	// Load secrets
	cfg.Secrets = make(map[string]string)
	if cfg.Devices.LastMile.Access.Auth.SecretRef != "" {
		password, err := loadSecret(cfg.Devices.LastMile.Access.Auth.SecretRef)
		if err != nil {
			return nil, fmt.Errorf("failed to load secret %s: %w", cfg.Devices.LastMile.Access.Auth.SecretRef, err)
		}
		cfg.Secrets[cfg.Devices.LastMile.Access.Auth.SecretRef] = password
	}

	return &cfg, nil
}

func loadSecret(name string) (string, error) {
	// Try Docker secret first
	secretPath := fmt.Sprintf("/run/secrets/%s", name)
	if data, err := os.ReadFile(secretPath); err == nil {
		return string(data), nil
	}

	// Fall back to environment variable
	if value := os.Getenv(name); value != "" {
		return value, nil
	}

	// Try local secrets directory
	localPath := fmt.Sprintf("./secrets/%s.txt", name)
	if data, err := os.ReadFile(localPath); err == nil {
		return string(data), nil
	}

	return "", fmt.Errorf("secret %s not found", name)
}