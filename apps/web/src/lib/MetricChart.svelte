<script lang="ts">
	type Sample = {
		timestamp: string;
		value: number;
	};

	type Props = {
		title: string;
		subtitle?: string;
		samples: Sample[];
		unit?: string;
		max?: number;
	};

	let { title, subtitle = '', samples, unit = '%', max = 100 }: Props = $props();

	const latest = $derived(samples.length > 0 ? samples[samples.length - 1].value : null);
	const average = $derived.by(() => {
		if (samples.length === 0) return null;
		return samples.reduce((sum, sample) => sum + sample.value, 0) / samples.length;
	});
	const peak = $derived.by(() => {
		if (samples.length === 0) return null;
		return Math.max(...samples.map((sample) => sample.value));
	});

	function formatValue(value: number | null) {
		if (value == null) return '—';
		return `${value.toFixed(1)}${unit}`;
	}

	function heightPercent(value: number) {
		if (!Number.isFinite(value) || max <= 0) return 0;
		return Math.min(100, Math.max(0, (value / max) * 100));
	}
</script>

<figure class="histogram-card">
	<figcaption class="histogram-head">
		<div>
			<h4>{title}</h4>
			{#if subtitle}
				<span class="muted small">{subtitle}</span>
			{/if}
		</div>
		<strong class="histogram-current">{formatValue(latest)}</strong>
	</figcaption>

	<div class="histogram-plot">
		<div class="histogram-lines" aria-hidden="true">
			<span></span>
			<span></span>
			<span></span>
		</div>
		{#if samples.length === 0}
			<div class="histogram-empty muted small">Collecting samples…</div>
		{:else}
			<div class="histogram-bars" role="img" aria-label={`${title} history`}>
				{#each samples as sample, index (index)}
					<span
						class={`histogram-bar${index === samples.length - 1 ? ' latest' : ''}`}
						style={`height: ${heightPercent(sample.value)}%`}
						title={`${formatValue(sample.value)} · ${new Date(sample.timestamp).toLocaleTimeString()}`}
					></span>
				{/each}
			</div>
		{/if}
	</div>

	<div class="histogram-stats muted small">
		<span>Avg {formatValue(average)}</span>
		<span>Peak {formatValue(peak)}</span>
		<span>{samples.length} samples · last 60 min</span>
	</div>
</figure>
