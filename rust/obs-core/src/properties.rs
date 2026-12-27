//! Property lists for settings UIs, counterpart of `obs-properties.c`.

use crate::data::{Data, Value};

/// Kind of a property control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyType {
    Bool,
    Int,
    Float,
    Text,
    List,
    Color,
    Path,
    Button,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub description: String,
    pub kind: PropertyType,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// Choices for `List`.
    pub items: Vec<String>,
    /// Hidden properties are not shown in a UI.
    pub visible: bool,
}

impl Property {
    fn new(name: &str, description: &str, kind: PropertyType, default: Value) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            kind,
            default,
            min: None,
            max: None,
            step: None,
            items: Vec::new(),
            visible: true,
        }
    }
}

/// Ordered property list, counterpart of `obs_properties_t`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Properties {
    list: Vec<Property>,
}

impl Properties {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_bool(&mut self, name: &str, description: &str, default: bool) -> Property {
        self.list
            .push(Property::new(name, description, PropertyType::Bool, Value::Bool(default)));
        self.list.last().unwrap().clone()
    }

    pub fn add_int(&mut self, name: &str, description: &str, default: i64) -> Property {
        self.list
            .push(Property::new(name, description, PropertyType::Int, Value::Int(default)));
        self.list.last().unwrap().clone()
    }

    pub fn add_float(&mut self, name: &str, description: &str, default: f64) -> Property {
        self.list
            .push(Property::new(name, description, PropertyType::Float, Value::Float(default)));
        self.list.last().unwrap().clone()
    }

    pub fn add_text(&mut self, name: &str, description: &str, default: &str) -> Property {
        self.list.push(Property::new(
            name,
            description,
            PropertyType::Text,
            Value::String(default.to_string()),
        ));
        self.list.last().unwrap().clone()
    }

    /// Color is stored as `0xRRGGBBAA`.
    pub fn add_color(&mut self, name: &str, description: &str, default_rgba: u32) -> Property {
        self.list.push(Property::new(
            name,
            description,
            PropertyType::Color,
            Value::Int(default_rgba as i64),
        ));
        self.list.last().unwrap().clone()
    }

    pub fn add_list(&mut self, name: &str, description: &str, items: &[&str]) -> Property {
        let mut prop = Property::new(
            name,
            description,
            PropertyType::List,
            Value::Int(0),
        );
        prop.items = items.iter().map(|s| s.to_string()).collect();
        self.list.push(prop);
        self.list.last().unwrap().clone()
    }

    pub fn add_button(&mut self, name: &str, description: &str) -> Property {
        self.list
            .push(Property::new(name, description, PropertyType::Button, Value::None));
        self.list.last().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Property> {
        self.list.iter()
    }

    pub fn get(&self, name: &str) -> Option<&Property> {
        self.list.iter().find(|p| p.name == name)
    }

    pub fn hide(&mut self, name: &str) -> bool {
        match self.list.iter_mut().find(|p| p.name == name) {
            Some(p) => {
                p.visible = false;
                true
            }
            None => false,
        }
    }

    /// Default settings described by this property list.
    pub fn defaults(&self) -> Data {
        let mut data = Data::new();
        for prop in &self.list {
            if prop.kind != PropertyType::Button {
                data.set(&prop.name, prop.default.clone());
            }
        }
        data
    }
}

impl Property {
    pub fn set_range(mut self, min: f64, max: f64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }

    pub fn set_step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_skip_buttons() {
        let mut props = Properties::new();
        props.add_bool("enabled", "Enabled", true);
        props.add_color("color", "Color", 0xFF00_00FF);
        props.add_button("reset", "Reset");
        let defaults = props.defaults();
        assert_eq!(defaults.get_bool("enabled"), Some(true));
        assert_eq!(defaults.get_int("color"), Some(0xFF00_00FF));
        assert!(!defaults.has("reset"));
    }
}
