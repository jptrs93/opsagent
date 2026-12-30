function discovery(settings) {
    return settings.discovery ??= {routing: {}};
}

export function externalRoutes(current, kind) {
    const endpoints = current?.routing[kind]?.endpoints || [];
    return endpoints.map(endpoint => kind === "public" ? endpoint.address : endpoint).join(", ");
}

export function setExternalRoutes(settings, kind, text) {
    const routing = discovery(settings).routing;
    const addresses = text.split(",").map(s => s.trim()).filter(Boolean);
    if (!addresses.length) {
        delete routing[kind];
        return;
    }
    routing[kind] = {endpoints: kind === "public" ? addresses.map(address => ({address})) : addresses};
}
