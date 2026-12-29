//! Pruebas para validar el catálogo `data/services_db.json` frente a `data/services_db.schema.json`.

use std::collections::HashSet;

use serde_json::Value;

const DB_JSON: &str = include_str!("../data/services_db.json");
const SCHEMA_JSON: &str = include_str!("../data/services_db.schema.json");

#[test]
fn validates_services_db_against_schema_rules() {
    let schema: Value =
        serde_json::from_str(SCHEMA_JSON).expect("services_db.schema.json debe ser JSON válido");
    let allowed_risks: Vec<&str> = schema["items"]["properties"]["riesgo"]["enum"]
        .as_array()
        .expect("El esquema debe definir enum de riesgo")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let allowed_actions: Vec<&str> = schema["items"]["properties"]["accion_sugerida"]["enum"]
        .as_array()
        .expect("El esquema debe definir enum de accion_sugerida")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let allowed_types: Vec<&str> = schema["items"]["properties"]["tipo"]["enum"]
        .as_array()
        .expect("El esquema debe definir enum de tipo")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let allowed_props: HashSet<&str> = schema["items"]["properties"]
        .as_object()
        .expect("El esquema debe definir properties")
        .keys()
        .map(String::as_str)
        .collect();

    let entries: Vec<Value> =
        serde_json::from_str(DB_JSON).expect("services_db.json debe ser un array JSON válido");
    assert!(
        entries.len() >= 15,
        "services_db.json debe contener fichas curadas suficientes"
    );

    let mut seen_keys = HashSet::new();
    for (idx, item) in entries.iter().enumerate() {
        let obj = item
            .as_object()
            .unwrap_or_else(|| panic!("Entrada #{idx} debe ser un objeto JSON"));

        for key in obj.keys() {
            assert!(
                allowed_props.contains(key.as_str()),
                "Propiedad no permitida en entrada #{idx}: {key}"
            );
        }

        for req in ["nombre", "descripcion", "impacto", "riesgo"] {
            let val = obj
                .get(req)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("Falta campo requerido '{req}' en entrada #{idx}"));
            assert!(
                !val.trim().is_empty(),
                "Campo '{req}' vacío en entrada #{idx}"
            );
        }

        let nombre = obj["nombre"].as_str().unwrap();
        let riesgo = obj["riesgo"].as_str().unwrap();
        assert!(
            allowed_risks.contains(&riesgo),
            "Riesgo inválido '{riesgo}' en {nombre}"
        );

        let tipo = obj
            .get("tipo")
            .and_then(Value::as_str)
            .unwrap_or("Servicio");
        assert!(
            allowed_types.contains(&tipo),
            "Tipo inválido '{tipo}' en {nombre}"
        );

        if let Some(action) = obj.get("accion_sugerida").and_then(Value::as_str) {
            assert!(
                allowed_actions.contains(&action),
                "accion_sugerida inválida '{action}' en {nombre}"
            );
        }

        for opt_str in ["categoria", "patron", "nota_efecto_secundario"] {
            if let Some(val) = obj.get(opt_str) {
                let s = val
                    .as_str()
                    .unwrap_or_else(|| panic!("'{opt_str}' debe ser string en {nombre}"));
                assert!(!s.trim().is_empty(), "'{opt_str}' vacío en {nombre}");
            }
        }

        let unique_key = format!(
            "{}:{}",
            tipo.to_ascii_lowercase(),
            nombre.to_ascii_lowercase()
        );
        assert!(
            seen_keys.insert(unique_key),
            "Entrada duplicada en services_db.json: {tipo} / {nombre}"
        );
    }
}
