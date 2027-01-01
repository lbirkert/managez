<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';

	const projectId = $derived(page.params.projectId ?? '');

	$effect(() => {
		if (projectId) {
			void goto(`/projects/${projectId}/permissions`, { replaceState: true });
		}
	});
</script>

<div class="card empty">
	<p class="muted">Redirecting to permissions…</p>
</div>
