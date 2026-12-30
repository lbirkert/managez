<script lang="ts">
	type Sample = {
		timestamp: string;
		value: number;
	};

	type Tone = 'cpu' | 'memory' | 'disk' | 'neutral';

	type Props = {
		title: string;
		subtitle?: string;
		samples: Sample[];
		unit?: string;
		max?: number;
		tone?: Tone;
		detail?: string;
	};

	let {
		title,
		subtitle = '',
		samples,
		unit = '%',
		max = 100,
		tone = 'neutral',
		detail = ''
	}: Props = $props();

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

	function pointY(value: number) {
		return 4 + (100 - heightPercent(value)) * 0.92;
	}

	const linePoints = $derived.by(() => {
		if (samples.length === 0) return '';
		if (samples.length === 1) {
			const y = pointY(samples[0].value).toFixed(2);
			return `1,${y} 99,${y}`;
		}
		return samples
			.map((sample, index) => {
				const x = 1 + (index / (samples.length - 1)) * 98;
				return `${x.toFixed(2)},${pointY(sample.value).toFixed(2)}`;
			})
			.join(' ');
	});

	const areaPoints = $derived(linePoints ? `1,100 ${linePoints} 99,100` : '');

	const lastPoint = $derived.by(() => {
		if (samples.length === 0) return null;
		const last = samples[samples.length - 1];
		return { x: 99, y: pointY(last.value) };
	});
</script>

<figure class={`histogram-card tone-${tone}`}>
	<figcaption class="histogram-head">
		<div>
			<h4>{title}</h4>
			{#if subtitle}
				<span class="muted small">{subtitle}</span>
			{/if}
		</div>
		<div class="histogram-current">
			{#if detail}
				<span class="histogram-current-detail">{detail}</span>
			{/if}
			<strong>{formatValue(latest)}</strong>
		</div>
	</figcaption>

	<div class="histogram-plot">
		<div class="histogram-lines" aria-hidden="true">
			<span></span>
			<span></span>
			<span></span>
			<span></span>
		</div>
		{#if samples.length === 0}
			<div class="histogram-empty muted small">Collecting samples…</div>
		{:else}
			<svg
				class="histogram-svg"
				viewBox="0 0 100 100"
				preserveAspectRatio="none"
				role="img"
				aria-label={`${title} history`}
			>
				<polygon points={areaPoints} fill="currentColor" opacity="0.16" />
				<polyline
					points={linePoints}
					fill="none"
					stroke="currentColor"
					stroke-width="2"
					stroke-linejoin="round"
					stroke-linecap="round"
					vector-effect="non-scaling-stroke"
				/>
			</svg>
			{#if lastPoint}
				<span
					class="histogram-dot"
					style={`left: ${lastPoint.x}%; top: ${lastPoint.y}%`}
					title={formatValue(latest)}
				></span>
			{/if}
		{/if}
	</div>

	<div class="histogram-stats muted small">
		<span>Avg {formatValue(average)}</span>
		<span>Peak {formatValue(peak)}</span>
		<span>{samples.length} samples · last 60 min</span>
	</div>
</figure>
