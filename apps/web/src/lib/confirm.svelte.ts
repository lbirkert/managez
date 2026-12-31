export type ConfirmOptions = {
	title: string;
	message: string;
	confirmLabel?: string;
	cancelLabel?: string;
	danger?: boolean;
};

type PendingConfirm = ConfirmOptions & {
	resolve: (confirmed: boolean) => void;
};

export const confirmState = $state<{ current: PendingConfirm | null }>({
	current: null
});

export function confirmAction(options: ConfirmOptions): Promise<boolean> {
	return new Promise((resolve) => {
		if (confirmState.current) {
			confirmState.current.resolve(false);
		}
		confirmState.current = { ...options, resolve };
	});
}

export function resolveConfirm(confirmed: boolean) {
	const current = confirmState.current;
	confirmState.current = null;
	current?.resolve(confirmed);
}
