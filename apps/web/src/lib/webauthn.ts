export type PublicKeyCredentialJSON = {
	id: string;
	rawId: string;
	type: string;
	response: Record<string, unknown>;
	clientExtensionResults: AuthenticationExtensionsClientOutputs;
};

function base64UrlToBuffer(value: string): ArrayBuffer {
	const normalized = value.replace(/-/g, '+').replace(/_/g, '/');
	const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, '=');
	const binary = atob(padded);
	const bytes = new Uint8Array(binary.length);
	for (let i = 0; i < binary.length; i += 1) {
		bytes[i] = binary.charCodeAt(i);
	}
	return bytes.buffer;
}

function bufferToBase64Url(buffer: ArrayBuffer | null | undefined): string | undefined {
	if (!buffer) return undefined;
	const bytes = new Uint8Array(buffer);
	let binary = '';
	for (const byte of bytes) binary += String.fromCharCode(byte);
	return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
}

export function passkeysAvailable(): boolean {
	return typeof window !== 'undefined' && 'PublicKeyCredential' in window && !!navigator.credentials;
}

type CredentialDescriptor = { id: string; type?: string; transports?: string[] };

type CreationOptions = {
	publicKey: {
		challenge: string;
		user: { id: string } & Record<string, unknown>;
		excludeCredentials?: CredentialDescriptor[];
		[key: string]: unknown;
	};
};

type RequestOptions = {
	publicKey: {
		challenge: string;
		allowCredentials?: CredentialDescriptor[];
		[key: string]: unknown;
	};
};

function decodeDescriptors(items?: CredentialDescriptor[]) {
	return items?.map((item) => ({
		...item,
		id: base64UrlToBuffer(item.id)
	}));
}

export async function createPasskey(options: CreationOptions): Promise<PublicKeyCredentialJSON> {
	const publicKey: PublicKeyCredentialCreationOptions = {
		...(options.publicKey as unknown as PublicKeyCredentialCreationOptions),
		challenge: base64UrlToBuffer(options.publicKey.challenge),
		user: {
			...(options.publicKey.user as unknown as PublicKeyCredentialUserEntity),
			id: base64UrlToBuffer(options.publicKey.user.id)
		},
		excludeCredentials: decodeDescriptors(options.publicKey.excludeCredentials) as
			| PublicKeyCredentialDescriptor[]
			| undefined
	};

	const credential = await navigator.credentials.create({ publicKey });
	if (!credential || credential.type !== 'public-key') {
		throw new Error('Passkey creation was cancelled');
	}
	const pk = credential as PublicKeyCredential;
	const response = pk.response as AuthenticatorAttestationResponse;
	const transports =
		typeof response.getTransports === 'function' ? response.getTransports() : undefined;
	return {
		id: pk.id,
		rawId: bufferToBase64Url(pk.rawId) ?? '',
		type: pk.type,
		response: {
			attestationObject: bufferToBase64Url(response.attestationObject),
			clientDataJSON: bufferToBase64Url(response.clientDataJSON),
			transports
		},
		clientExtensionResults: pk.getClientExtensionResults()
	};
}

export async function getPasskey(options: RequestOptions): Promise<PublicKeyCredentialJSON> {
	const publicKey: PublicKeyCredentialRequestOptions = {
		...(options.publicKey as unknown as PublicKeyCredentialRequestOptions),
		challenge: base64UrlToBuffer(options.publicKey.challenge),
		allowCredentials: decodeDescriptors(options.publicKey.allowCredentials) as
			| PublicKeyCredentialDescriptor[]
			| undefined
	};

	const credential = await navigator.credentials.get({ publicKey });
	if (!credential || credential.type !== 'public-key') {
		throw new Error('Passkey sign-in was cancelled');
	}
	const pk = credential as PublicKeyCredential;
	const response = pk.response as AuthenticatorAssertionResponse;
	return {
		id: pk.id,
		rawId: bufferToBase64Url(pk.rawId) ?? '',
		type: pk.type,
		response: {
			authenticatorData: bufferToBase64Url(response.authenticatorData),
			clientDataJSON: bufferToBase64Url(response.clientDataJSON),
			signature: bufferToBase64Url(response.signature),
			userHandle: bufferToBase64Url(response.userHandle)
		},
		clientExtensionResults: pk.getClientExtensionResults()
	};
}

export function passkeyErrorMessage(error: unknown): string {
	if (error instanceof DOMException) {
		if (error.name === 'NotAllowedError') return 'Passkey request was cancelled or timed out';
		if (error.name === 'InvalidStateError') return 'This passkey is already registered';
		if (error.name === 'SecurityError') return 'Passkey requires a secure origin';
	}
	if (error instanceof Error && error.message) return error.message;
	return 'Passkey request failed';
}
