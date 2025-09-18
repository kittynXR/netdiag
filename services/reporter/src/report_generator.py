import asyncio
import io
from datetime import datetime
from pathlib import Path
from typing import Any, Dict, List, Optional

import matplotlib
import matplotlib.pyplot as plt
import pandas as pd
import seaborn as sns
from jinja2 import Environment, FileSystemLoader
from weasyprint import HTML, CSS

from .config import Config
from .metrics_client import MetricsClient

# Use non-interactive backend for matplotlib
matplotlib.use('Agg')

# Set style for better looking plots
plt.style.use('seaborn-v0_8-darkgrid')
sns.set_palette("husl")


class ReportGenerator:
    """Generate PDF reports from metrics data"""

    def __init__(self, config: Config, metrics_client: MetricsClient):
        self.config = config
        self.metrics_client = metrics_client

        # Setup Jinja2 environment
        template_dir = Path(__file__).parent.parent / 'templates'
        self.env = Environment(
            loader=FileSystemLoader(str(template_dir)),
            autoescape=True
        )

        # Output directory
        self.output_dir = Path(config.reporting.bundle.path)
        self.output_dir.mkdir(parents=True, exist_ok=True)

    async def generate_report(
        self,
        template: str,
        start_time: datetime,
        end_time: datetime,
        output_path: str
    ) -> str:
        """Generate a PDF report"""

        # Fetch metrics data
        data = await self._fetch_report_data(start_time, end_time)

        # Generate charts
        charts = await self._generate_charts(data, start_time, end_time)

        # Render HTML
        html_content = self._render_template(template, data, charts, start_time, end_time)

        # Convert to PDF
        pdf_path = self._generate_pdf(html_content, output_path)

        return pdf_path

    async def _fetch_report_data(self, start_time: datetime, end_time: datetime) -> Dict[str, Any]:
        """Fetch all required metrics data"""

        # Define queries
        queries = {
            # Network health
            'latency_p95': 'histogram_quantile(0.95, sum by (target) (rate(netdiag_icmp_rtt_ms_bucket[5m])))',
            'packet_loss': 'avg by (target) (netdiag_icmp_loss_percent)',
            'jitter': 'avg by (target) (netdiag_icmp_jitter_ms)',

            # Streaming metrics
            'rtmp_bandwidth': 'avg by (server) (netdiag_rtmp_upload_bandwidth_mbps)',
            'stream_health': 'avg(netdiag_stream_health_score)',
            'tcp_retrans': 'sum by (target) (rate(netdiag_tcp_retransmits_total[5m]))',

            # Modem metrics
            'modem_power_ds': 'avg by (channel) (netdiag_modem_downstream_power_dbmv)',
            'modem_snr': 'avg by (channel) (netdiag_modem_downstream_snr_db)',
            'modem_errors': 'sum by (channel) (increase(netdiag_modem_uncorrectable_errors_total[1h]))',

            # Route stability
            'route_changes': 'sum(increase(netdiag_mtr_route_changed_total[24h]))',

            # SLO compliance
            'slo_latency_burn': 'avg(slo:netdiag_icmp_latency_p95_5m > 25)',
            'slo_loss_burn': 'avg(slo:netdiag_packet_loss_percent_5m > 0.25)',
        }

        # Fetch data concurrently
        tasks = {
            name: self.metrics_client.query_range(query, start_time, end_time)
            for name, query in queries.items()
        }

        results = await asyncio.gather(*tasks.values())

        return dict(zip(tasks.keys(), results))

    async def _generate_charts(
        self,
        data: Dict[str, Any],
        start_time: datetime,
        end_time: datetime
    ) -> Dict[str, str]:
        """Generate charts and return as base64 encoded strings"""

        charts = {}

        # Latency over time
        charts['latency_chart'] = self._create_latency_chart(data['latency_p95'])

        # Packet loss heatmap
        charts['loss_heatmap'] = self._create_loss_heatmap(data['packet_loss'])

        # Modem signal quality
        charts['modem_chart'] = self._create_modem_chart(
            data['modem_power_ds'],
            data['modem_snr']
        )

        # TCP quality
        charts['tcp_chart'] = self._create_tcp_quality_chart(data['tcp_retrans'])

        # SLO burn rate
        charts['slo_chart'] = self._create_slo_chart(
            data['slo_latency_burn'],
            data['slo_loss_burn']
        )

        return charts

    def _create_latency_chart(self, latency_data: pd.DataFrame) -> str:
        """Create latency over time chart"""
        fig, ax = plt.subplots(figsize=(10, 6))

        if not latency_data.empty:
            for target in latency_data['target'].unique():
                target_data = latency_data[latency_data['target'] == target]
                ax.plot(target_data.index, target_data['value'], label=target, linewidth=2)

        ax.set_xlabel('Time')
        ax.set_ylabel('Latency p95 (ms)')
        ax.set_title('Network Latency (95th Percentile)')
        ax.legend(loc='upper left', bbox_to_anchor=(1, 1))
        ax.grid(True, alpha=0.3)

        # Add SLO line
        ax.axhline(y=25, color='red', linestyle='--', alpha=0.5, label='SLO Target')

        plt.tight_layout()
        return self._fig_to_base64(fig)

    def _create_loss_heatmap(self, loss_data: pd.DataFrame) -> str:
        """Create packet loss heatmap"""
        fig, ax = plt.subplots(figsize=(12, 6))

        if not loss_data.empty:
            # Pivot data for heatmap
            pivot = loss_data.pivot(index='target', columns=loss_data.index, values='value')

            # Create heatmap
            sns.heatmap(
                pivot,
                cmap='RdYlGn_r',
                cbar_kws={'label': 'Packet Loss %'},
                ax=ax,
                vmin=0,
                vmax=1
            )

        ax.set_title('Packet Loss Heatmap')
        plt.tight_layout()
        return self._fig_to_base64(fig)

    def _create_modem_chart(self, power_data: pd.DataFrame, snr_data: pd.DataFrame) -> str:
        """Create modem signal quality chart"""
        fig, (ax1, ax2) = plt.subplots(2, 1, figsize=(10, 8))

        # Power levels
        if not power_data.empty:
            for channel in power_data['channel'].unique():
                channel_data = power_data[power_data['channel'] == channel]
                ax1.plot(channel_data.index, channel_data['value'],
                        label=f"Channel {channel}", linewidth=2)

        ax1.set_ylabel('Power (dBmV)')
        ax1.set_title('Downstream Power Levels')
        ax1.axhline(y=0, color='green', linestyle='--', alpha=0.5)
        ax1.axhline(y=-7, color='orange', linestyle='--', alpha=0.5)
        ax1.axhline(y=7, color='orange', linestyle='--', alpha=0.5)
        ax1.legend()
        ax1.grid(True, alpha=0.3)

        # SNR
        if not snr_data.empty:
            for channel in snr_data['channel'].unique():
                channel_data = snr_data[snr_data['channel'] == channel]
                ax2.plot(channel_data.index, channel_data['value'],
                        label=f"Channel {channel}", linewidth=2)

        ax2.set_xlabel('Time')
        ax2.set_ylabel('SNR (dB)')
        ax2.set_title('Downstream SNR')
        ax2.axhline(y=35, color='green', linestyle='--', alpha=0.5, label='Good')
        ax2.axhline(y=30, color='orange', linestyle='--', alpha=0.5, label='Marginal')
        ax2.legend()
        ax2.grid(True, alpha=0.3)

        plt.tight_layout()
        return self._fig_to_base64(fig)

    def _create_tcp_quality_chart(self, retrans_data: pd.DataFrame) -> str:
        """Create TCP retransmission chart"""
        fig, ax = plt.subplots(figsize=(10, 6))

        if not retrans_data.empty:
            for target in retrans_data['target'].unique():
                target_data = retrans_data[retrans_data['target'] == target]
                ax.plot(target_data.index, target_data['value'],
                       label=target, linewidth=2)

        ax.set_xlabel('Time')
        ax.set_ylabel('Retransmissions/sec')
        ax.set_title('TCP Retransmission Rate')
        ax.legend()
        ax.grid(True, alpha=0.3)

        plt.tight_layout()
        return self._fig_to_base64(fig)

    def _create_slo_chart(self, latency_burn: pd.DataFrame, loss_burn: pd.DataFrame) -> str:
        """Create SLO burn rate chart"""
        fig, (ax1, ax2) = plt.subplots(1, 2, figsize=(12, 5))

        # Latency SLO
        if not latency_burn.empty:
            burn_pct = latency_burn['value'].mean() * 100
            ax1.bar(['Latency SLO'], [burn_pct], color='red' if burn_pct > 50 else 'green')
            ax1.set_ylim(0, 100)
            ax1.set_ylabel('Burn Rate %')
            ax1.set_title('Latency SLO Compliance')

        # Loss SLO
        if not loss_burn.empty:
            burn_pct = loss_burn['value'].mean() * 100
            ax2.bar(['Packet Loss SLO'], [burn_pct], color='red' if burn_pct > 50 else 'green')
            ax2.set_ylim(0, 100)
            ax2.set_ylabel('Burn Rate %')
            ax2.set_title('Packet Loss SLO Compliance')

        plt.tight_layout()
        return self._fig_to_base64(fig)

    def _fig_to_base64(self, fig) -> str:
        """Convert matplotlib figure to base64 string"""
        buf = io.BytesIO()
        fig.savefig(buf, format='png', dpi=150, bbox_inches='tight')
        buf.seek(0)
        plt.close(fig)

        import base64
        return base64.b64encode(buf.read()).decode('utf-8')

    def _render_template(
        self,
        template_name: str,
        data: Dict[str, Any],
        charts: Dict[str, str],
        start_time: datetime,
        end_time: datetime
    ) -> str:
        """Render HTML template"""

        template = self.env.get_template(f'{template_name}_report.html')

        # Calculate summary statistics
        summary = self._calculate_summary(data)

        context = {
            'title': f'Network Diagnostics Report - {self.config.deployment.name}',
            'deployment': self.config.deployment.name,
            'start_time': start_time,
            'end_time': end_time,
            'duration': end_time - start_time,
            'generated_at': datetime.now(),
            'data': data,
            'charts': charts,
            'summary': summary,
            'config': self.config,
        }

        return template.render(**context)

    def _calculate_summary(self, data: Dict[str, Any]) -> Dict[str, Any]:
        """Calculate summary statistics"""

        summary = {
            'overall_health': 'Good',
            'key_findings': [],
            'recommendations': [],
        }

        # Check latency
        if 'latency_p95' in data and not data['latency_p95'].empty:
            avg_latency = data['latency_p95']['value'].mean()
            if avg_latency > 50:
                summary['overall_health'] = 'Poor'
                summary['key_findings'].append(f"High latency detected: {avg_latency:.1f}ms average")
                summary['recommendations'].append("Contact ISP about latency issues")
            elif avg_latency > 25:
                summary['overall_health'] = 'Fair'
                summary['key_findings'].append(f"Elevated latency: {avg_latency:.1f}ms average")

        # Check packet loss
        if 'packet_loss' in data and not data['packet_loss'].empty:
            avg_loss = data['packet_loss']['value'].mean()
            if avg_loss > 1:
                summary['overall_health'] = 'Poor'
                summary['key_findings'].append(f"Significant packet loss: {avg_loss:.2f}%")
                summary['recommendations'].append("Check physical connections and modem status")

        # Check route changes
        if 'route_changes' in data and not data['route_changes'].empty:
            changes = data['route_changes']['value'].sum()
            if changes > 10:
                summary['key_findings'].append(f"Frequent route changes: {int(changes)} in 24h")
                summary['recommendations'].append("Network instability detected - monitor routing")

        return summary

    def _generate_pdf(self, html_content: str, output_path: str) -> str:
        """Generate PDF from HTML content"""

        # Create CSS for better formatting
        css = CSS(string='''
            @page {
                size: A4;
                margin: 2cm;
            }
            body {
                font-family: Arial, sans-serif;
                line-height: 1.6;
            }
            h1, h2, h3 {
                color: #333;
            }
            .chart {
                page-break-inside: avoid;
                margin: 20px 0;
            }
            table {
                border-collapse: collapse;
                width: 100%;
                margin: 20px 0;
            }
            th, td {
                border: 1px solid #ddd;
                padding: 8px;
                text-align: left;
            }
            th {
                background-color: #f2f2f2;
            }
            .summary-box {
                background-color: #f9f9f9;
                border: 1px solid #ddd;
                padding: 15px;
                margin: 20px 0;
                border-radius: 5px;
            }
        ''')

        # Generate PDF
        HTML(string=html_content).write_pdf(output_path, stylesheets=[css])

        return output_path