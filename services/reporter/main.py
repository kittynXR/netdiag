#!/usr/bin/env python3

import asyncio
import logging
import os
import sys
from datetime import datetime, timedelta
from pathlib import Path
from typing import Optional

import click
import structlog
import yaml
from aiohttp import web

from src.config import Config
from src.metrics_client import MetricsClient
from src.report_generator import ReportGenerator
from src.bundle_creator import BundleCreator
from src.server import create_app

# Configure structured logging
structlog.configure(
    processors=[
        structlog.stdlib.filter_by_level,
        structlog.stdlib.add_logger_name,
        structlog.stdlib.add_log_level,
        structlog.stdlib.PositionalArgumentsFormatter(),
        structlog.processors.TimeStamper(fmt="iso"),
        structlog.processors.StackInfoRenderer(),
        structlog.processors.format_exc_info,
        structlog.dev.ConsoleRenderer()
    ],
    context_class=dict,
    logger_factory=structlog.stdlib.LoggerFactory(),
    wrapper_class=structlog.stdlib.BoundLogger,
    cache_logger_on_first_use=True,
)

logger = structlog.get_logger()


@click.group()
@click.option('--config', '-c',
              default='/etc/netdiag/config.yaml',
              type=click.Path(exists=True),
              help='Path to configuration file')
@click.option('--log-level', '-l',
              default='info',
              type=click.Choice(['debug', 'info', 'warning', 'error']),
              help='Log level')
@click.pass_context
def cli(ctx, config, log_level):
    """NetDiag Reporter - Generate ISP-ready reports and bundles"""

    # Set log level
    logging.basicConfig(
        format="%(message)s",
        stream=sys.stdout,
        level=getattr(logging, log_level.upper()),
    )

    # Load configuration
    with open(config, 'r') as f:
        config_data = yaml.safe_load(f)

    ctx.obj = Config(**config_data)
    logger.info("Configuration loaded", deployment=ctx.obj.deployment.name)


@cli.command()
@click.option('--last', '-l',
              default='24h',
              help='Time range (e.g., 24h, 7d, 1h)')
@click.option('--output', '-o',
              default='report.pdf',
              type=click.Path(),
              help='Output PDF file')
@click.option('--template', '-t',
              default='isp',
              type=click.Choice(['isp', 'executive', 'technical']),
              help='Report template')
@click.pass_context
async def generate(ctx, last, output, template):
    """Generate a PDF report"""
    config = ctx.obj

    # Parse time range
    end_time = datetime.now()
    if last.endswith('h'):
        hours = int(last[:-1])
        start_time = end_time - timedelta(hours=hours)
    elif last.endswith('d'):
        days = int(last[:-1])
        start_time = end_time - timedelta(days=days)
    else:
        click.echo(f"Invalid time range: {last}")
        sys.exit(1)

    logger.info("Generating report",
                template=template,
                start=start_time.isoformat(),
                end=end_time.isoformat())

    try:
        # Initialize clients
        metrics_client = MetricsClient(config)
        generator = ReportGenerator(config, metrics_client)

        # Generate report
        await generator.generate_report(
            template=template,
            start_time=start_time,
            end_time=end_time,
            output_path=output
        )

        logger.info("Report generated successfully", output=output)
        click.echo(f"Report saved to: {output}")

    except Exception as e:
        logger.error("Report generation failed", error=str(e))
        click.echo(f"Error: {e}")
        sys.exit(1)


@cli.command()
@click.option('--last', '-l',
              default='24h',
              help='Time range (e.g., 24h, 7d)')
@click.option('--output', '-o',
              required=True,
              type=click.Path(),
              help='Output bundle path')
@click.option('--include-pcaps/--no-pcaps',
              default=True,
              help='Include PCAP files')
@click.option('--include-logs/--no-logs',
              default=True,
              help='Include modem logs')
@click.pass_context
async def bundle(ctx, last, output, include_pcaps, include_logs):
    """Create an ISP support bundle"""
    config = ctx.obj

    # Parse time range
    end_time = datetime.now()
    if last.endswith('h'):
        hours = int(last[:-1])
        start_time = end_time - timedelta(hours=hours)
    elif last.endswith('d'):
        days = int(last[:-1])
        start_time = end_time - timedelta(days=days)
    else:
        click.echo(f"Invalid time range: {last}")
        sys.exit(1)

    logger.info("Creating support bundle",
                start=start_time.isoformat(),
                end=end_time.isoformat(),
                include_pcaps=include_pcaps,
                include_logs=include_logs)

    try:
        # Initialize clients
        metrics_client = MetricsClient(config)
        generator = ReportGenerator(config, metrics_client)
        bundler = BundleCreator(config, metrics_client, generator)

        # Create bundle
        bundle_path = await bundler.create_bundle(
            start_time=start_time,
            end_time=end_time,
            output_path=output,
            include_pcaps=include_pcaps,
            include_logs=include_logs
        )

        # Get bundle size
        size_mb = Path(bundle_path).stat().st_size / (1024 * 1024)

        logger.info("Bundle created successfully",
                   output=bundle_path,
                   size_mb=f"{size_mb:.1f}")
        click.echo(f"Bundle saved to: {bundle_path} ({size_mb:.1f} MB)")

    except Exception as e:
        logger.error("Bundle creation failed", error=str(e))
        click.echo(f"Error: {e}")
        sys.exit(1)


@cli.command()
@click.option('--host', '-h',
              default='0.0.0.0',
              help='Host to bind to')
@click.option('--port', '-p',
              default=8080,
              type=int,
              help='Port to bind to')
@click.pass_context
async def serve(ctx, host, port):
    """Start the reporter API server"""
    config = ctx.obj

    logger.info("Starting reporter API server", host=host, port=port)

    # Create and configure app
    app = await create_app(config)

    # Start server
    runner = web.AppRunner(app)
    await runner.setup()
    site = web.TCPSite(runner, host, port)

    try:
        await site.start()
        logger.info("Reporter API server started", url=f"http://{host}:{port}")

        # Keep running until interrupted
        await asyncio.Event().wait()

    except KeyboardInterrupt:
        logger.info("Shutting down reporter API server")
    finally:
        await runner.cleanup()


def main():
    """Main entry point with asyncio support"""
    if sys.version_info < (3, 8):
        click.echo("Python 3.8 or higher is required")
        sys.exit(1)

    # Handle async commands properly
    if len(sys.argv) > 1 and sys.argv[1] in ['generate', 'bundle', 'serve']:
        # These are async commands
        import asyncio

        # Get the command function
        ctx = click.Context(cli)
        cli.parse_args(ctx, sys.argv[1:])

        # Run async command
        loop = asyncio.get_event_loop()
        try:
            loop.run_until_complete(ctx.command.callback(**ctx.params))
        finally:
            loop.close()
    else:
        # Regular click handling for non-async commands
        cli()


if __name__ == '__main__':
    main()