//! Build the browser view adapters directly from the Rust model. The
//! browser does not implement a second wire codec or a second operation table.
use quote::quote;
use std::{env, fs, path::Path};
use syn::{Fields, Item};

fn camel(name: &str) -> String {
    let mut key = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
            continue;
        }
        key.push(if upper {
            c.to_ascii_uppercase()
        } else if key.is_empty() {
            c.to_ascii_lowercase()
        } else {
            c
        });
        upper = false;
    }
    key
}

// The existing components use short names for the cases of a selection.
fn case(name: &str) -> String {
    match name {
        "IPv4Address" | "IPv4Prefix" => "ipv4",
        "IPv6Address" | "IPv6Prefix" => "ipv6",
        "ContainerSpec" => "container",
        "AnyNode" => "any",
        "SpecificNode" => "specific",
        "DedicatedNodesScheduling" => "dedicatedNodes",
        "NodeProfileReference" => "reference",
        "InlineNodeProfile" => "inline",
        "LiteralEnv" | "String" | "Bool" => "literal",
        "SecretEnv" | "SecretCertSource" => "secret",
        "PlainValueEnv" => "plainValue",
        "AssetEnv" => "asset",
        "AddressEnv" => "address",
        "TlsPassthroughConfig" => "tlsPassthrough",
        "HttpsConfig" => "https",
        "AcmeCertSource" => "acme",
        "AuthzRules" => "rules",
        "AuthzTemplateGrant" => "template",
        "AuthzSpaceValues" => "spaces",
        "AuthzAllSpaces" => "allSpaces",
        "AuthzClusterScope" => "clusterScope",
        "AuthzDeploymentValues" => "deployments",
        "AuthzServiceAccountValues" => "serviceAccounts",
        "AuthzAllServiceAccounts" => "allServiceAccounts",
        "AuthzExactUsers" => "exactUsers",
        "AuthzAllUsers" => "allUsers",
        "AuthzExactServiceAccounts" => "exactServiceAccounts",
        "AuthzExactClusterServiceAccounts" => "exactClusterServiceAccounts",
        "ExactNodePermissions" => "exactPermissions",
        "AllNodePermissions" => "allPermissions",
        "AuthzArgument" => "argument",
        "AuthzAllow" => "allow",
        "AuthzDeny" => "deny",
        "SpacePeer" => "space",
        "DeploymentPeer" | "DeploymentId" => "deployment",
        "UserSessionId" => "userSession",
        "InstanceSessionId" => "instanceSession",
        "AgentSessionId" => "agentSession",
        "RuleRejection" => "group",
        "AccessRejection" => "access",
        "LawViolations" => "laws",
        // A direct rule and its template use the same resource key.
        _ if name.starts_with("Authz") && name.ends_with("Rule") => {
            let resource = name.trim_start_matches("Authz").trim_end_matches("Rule");
            return camel(resource.trim_end_matches("Template"));
        }
        _ => return camel(name),
    }
    .to_string()
}

fn generate(path: &Path, namespace: &str, code: &mut String) {
    let module: syn::Path = syn::parse_str(&format!("datamodel::{namespace}")).unwrap();
    let file = syn::parse_file(&fs::read_to_string(path).unwrap()).unwrap();
    for item in file.items {
        let (name, get, put) = match item {
            Item::Struct(s) if namespace != "operations" => {
                let name = s.ident;
                if !s.generics.params.is_empty() {
                    continue;
                }
                let has = |field: &str| {
                    s.fields
                        .iter()
                        .any(|f| f.ident.as_ref().is_some_and(|id| id == field))
                };
                if has("unredacted") && has("redacted") {
                    let logical = quote::format_ident!("Logical{}", name);
                    (
                        name,
                        quote! { Ok(#module::#logical::read(v)?.into()) },
                        quote! { #module::#logical::try_from(self.clone()).expect("valid partitions").js() },
                    )
                } else if let Fields::Unnamed(_) = s.fields {
                    (name, quote! { Ok(Self(read(v)?)) }, quote! { self.0.js() })
                } else {
                    let mut fields = Vec::new();
                    let mut setters = Vec::new();
                    for f in s.fields {
                        let field = f.ident.unwrap();
                        let key = camel(&field.to_string());
                        // Derive the digest from the final canonical input on every edit.
                        // The editor never has to duplicate the protocol's record codec.
                        if name == "ContainerSpec" && field == "input_digest" {
                            fields.push(quote! { #field: datamodel::signing::input_digest(&read::<datamodel::entities::core::Container>(&get(v,"container"))?.source) });
                        } else {
                            fields.push(quote! { #field: read(&get(v,#key))? });
                        }
                        let val = if key.ends_with("At") || key == "enrolledTime" {
                            quote! { as_date(self.#field.js()) }
                        } else {
                            quote! { self.#field.js() }
                        };
                        setters.push(quote! { set(&obj, #key, #val); });
                    }
                    (
                        name,
                        quote! { Ok(Self { #(#fields),* }) },
                        quote! {
                            let obj = Object::new(); #(#setters)* obj.into()
                        },
                    )
                }
            }
            Item::Enum(e)
                if namespace != "operations"
                    || matches!(e.ident.to_string().as_str(), "Entity" | "EntityType") =>
            {
                let name = e.ident;
                let mut cases = Vec::new();
                let mut arms = Vec::new();
                if e.variants.first().unwrap().discriminant.is_some() {
                    for variant in e.variants {
                        let id = variant.ident;
                        let (_, value) = variant.discriminant.unwrap();
                        cases.push(quote! { #value => Ok(Self::#id), });
                    }
                    let message = format!("Invalid {name}");
                    (
                        name,
                        quote! { match u32::read(v)? {
                            #(#cases)* _ => Err(bad(#message))
                        } },
                        quote! { (*self as u32).js() },
                    )
                } else {
                    let flat = matches!(
                        name.to_string().as_str(),
                        "CoreStateLeafValue"
                            | "ReportedStateLeafValue"
                            | "SourceCheckSource"
                            | "MetricsQueryMode"
                            | "MetricsQueryScope"
                            | "MetricResultsData"
                            | "SourceVersionsSource"
                    );
                    for variant in e.variants {
                        let id = variant.ident;
                        let key = case(&id.to_string());
                        cases.push(quote! {
                            let child = get(&union, #key);
                            if !child.is_null() && !child.is_undefined() { return Ok(Self::#id(read(&child)?)); }
                        });
                        arms.push(quote! { Self::#id(inner) => pair(#key, inner.js()), });
                    }
                    let union = if flat {
                        quote!(v.clone())
                    } else {
                        quote!(get(v, "value"))
                    };
                    let value = quote! {match self { #(#arms)* }};
                    let out = if flat {
                        value
                    } else {
                        quote!(pair("value", #value))
                    };
                    let message = format!("Choose a valid {name}");
                    (
                        name,
                        quote! {
                            let union = #union; #(#cases)* Err(bad(#message))
                        },
                        out,
                    )
                }
            }
            _ => continue,
        };
        code.push_str(
            &quote! {
                impl Model for #module::#name {
                    fn read(v:&JsValue) -> Result<Self,JsValue> { #get }
                    fn js(&self) -> JsValue { #put }
                }
            }
            .to_string(),
        );
        code.push('\n');
    }
}

fn main() {
    let src = Path::new("../../rust/crates/datamodel/src");
    println!("cargo:rerun-if-changed={}", src.display());
    let mut code = String::new();
    for ns in [
        "entities/core",
        "entities/reported",
        "materialised",
        "block",
        "wire",
        "projections",
        "control",
    ] {
        for entry in fs::read_dir(src.join("generated").join(ns)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "rs") {
                generate(&path, &ns.replace('/', "::"), &mut code);
            }
        }
    }
    for ns in ["protocols", "operations"] {
        generate(&src.join(format!("{ns}.rs")), ns, &mut code);
    }
    let output = Path::new(&env::var_os("OUT_DIR").unwrap()).join("model.rs");
    fs::write(output, code).unwrap();
}
