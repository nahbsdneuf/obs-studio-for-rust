//! Module/plugin registry: maps ids to factories for sources, encoders and
//! outputs. Counterpart of the module loading in `obs-module.c` and
//! `obs-core-modules.c`, without native shared libraries.

use crate::data::Data;
use crate::encoder::Encoder;
use crate::error::{ObsError, Result};
use crate::filter::Filter;
use crate::output::Output;
use crate::service::Service;
use crate::source::Source;
use crate::transition::Transition;
use std::collections::BTreeMap;

/// Description of a module (a plugin) and what it registered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleInfo {
    pub name: String,
    pub description: String,
    pub sources: Vec<String>,
    pub filters: Vec<String>,
    pub transitions: Vec<String>,
    pub services: Vec<String>,
    pub encoders: Vec<String>,
    pub outputs: Vec<String>,
}

pub trait SourceFactory: Send + Sync {
    fn create(&self, settings: &Data) -> Result<Box<dyn Source>>;
}

impl<F> SourceFactory for F
where
    F: Fn(&Data) -> Result<Box<dyn Source>> + Send + Sync,
{
    fn create(&self, settings: &Data) -> Result<Box<dyn Source>> {
        self(settings)
    }
}

pub trait EncoderFactory: Send + Sync {
    fn create(&self) -> Box<dyn Encoder>;
}

impl<F> EncoderFactory for F
where
    F: Fn() -> Box<dyn Encoder> + Send + Sync,
{
    fn create(&self) -> Box<dyn Encoder> {
        self()
    }
}

pub trait OutputFactory: Send + Sync {
    fn create(&self) -> Box<dyn Output>;
}

impl<F> OutputFactory for F
where
    F: Fn() -> Box<dyn Output> + Send + Sync,
{
    fn create(&self) -> Box<dyn Output> {
        self()
    }
}

/// A factory that builds a filter from settings.
pub type FilterFactory = Box<dyn Fn(&Data) -> Box<dyn Filter> + Send + Sync>;

/// A factory that builds a transition from settings.
pub type TransitionFactory = Box<dyn Fn(&Data) -> Box<dyn Transition> + Send + Sync>;

/// A factory that builds a service.
pub type ServiceFactory = Box<dyn Fn() -> Box<dyn Service> + Send + Sync>;

/// Factories and module descriptions known to a context.
#[derive(Default)]
pub struct Registry {
    sources: BTreeMap<String, Box<dyn SourceFactory>>,
    filters: BTreeMap<String, FilterFactory>,
    transitions: BTreeMap<String, TransitionFactory>,
    services: BTreeMap<String, ServiceFactory>,
    encoders: BTreeMap<String, Box<dyn EncoderFactory>>,
    outputs: BTreeMap<String, Box<dyn OutputFactory>>,
    modules: Vec<ModuleInfo>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_source<F>(&mut self, id: &str, factory: F)
    where
        F: Fn(&Data) -> Result<Box<dyn Source>> + Send + Sync + 'static,
    {
        self.sources.insert(id.to_string(), Box::new(factory));
    }

    pub fn register_filter<F>(&mut self, id: &str, factory: F)
    where
        F: Fn(&Data) -> Box<dyn Filter> + Send + Sync + 'static,
    {
        self.filters.insert(id.to_string(), Box::new(factory));
    }

    pub fn register_transition<F>(&mut self, id: &str, factory: F)
    where
        F: Fn(&Data) -> Box<dyn Transition> + Send + Sync + 'static,
    {
        self.transitions.insert(id.to_string(), Box::new(factory));
    }

    pub fn register_service<F>(&mut self, id: &str, factory: F)
    where
        F: Fn() -> Box<dyn Service> + Send + Sync + 'static,
    {
        self.services.insert(id.to_string(), Box::new(factory));
    }

    pub fn register_encoder<F>(&mut self, id: &str, factory: F)
    where
        F: Fn() -> Box<dyn Encoder> + Send + Sync + 'static,
    {
        self.encoders.insert(id.to_string(), Box::new(factory));
    }

    pub fn register_output<F>(&mut self, id: &str, factory: F)
    where
        F: Fn() -> Box<dyn Output> + Send + Sync + 'static,
    {
        self.outputs.insert(id.to_string(), Box::new(factory));
    }

    /// Record a module description for `obs info` style listings.
    pub fn register_module(&mut self, info: ModuleInfo) {
        self.modules.push(info);
    }

    pub fn modules(&self) -> &[ModuleInfo] {
        &self.modules
    }

    pub fn source_ids(&self) -> Vec<String> {
        self.sources.keys().cloned().collect()
    }

    pub fn filter_ids(&self) -> Vec<String> {
        self.filters.keys().cloned().collect()
    }

    pub fn transition_ids(&self) -> Vec<String> {
        self.transitions.keys().cloned().collect()
    }

    /// Create a filter of type `id` from settings.
    pub fn create_filter(&self, id: &str, settings: &Data) -> Result<Box<dyn Filter>> {
        let factory = self
            .filters
            .get(id)
            .ok_or_else(|| ObsError::UnknownFilter(id.to_string()))?;
        Ok(factory(settings))
    }

    /// Create a transition of type `id` from settings.
    pub fn create_transition(&self, id: &str, settings: &Data) -> Result<Box<dyn Transition>> {
        let factory = self
            .transitions
            .get(id)
            .ok_or_else(|| ObsError::UnknownTransition(id.to_string()))?;
        Ok(factory(settings))
    }

    pub fn service_ids(&self) -> Vec<String> {
        self.services.keys().cloned().collect()
    }

    /// Create a service of type `id` and apply `settings` to it.
    pub fn create_service(&self, id: &str, settings: &Data) -> Result<Box<dyn Service>> {
        let factory = self
            .services
            .get(id)
            .ok_or_else(|| ObsError::UnknownService(id.to_string()))?;
        let service = factory();
        service.update(settings);
        Ok(service)
    }

    pub fn encoder_ids(&self) -> Vec<String> {
        self.encoders.keys().cloned().collect()
    }

    pub fn output_ids(&self) -> Vec<String> {
        self.outputs.keys().cloned().collect()
    }

    pub fn create_source(&self, id: &str, settings: &Data) -> Result<Box<dyn Source>> {
        let factory = self
            .sources
            .get(id)
            .ok_or_else(|| ObsError::UnknownSourceType(id.to_string()))?;
        factory.create(settings)
    }

    pub fn create_encoder(&self, id: &str) -> Result<Box<dyn Encoder>> {
        let factory = self
            .encoders
            .get(id)
            .ok_or_else(|| ObsError::UnknownEncoder(id.to_string()))?;
        Ok(factory.create())
    }

    pub fn create_output(&self, id: &str) -> Result<Box<dyn Output>> {
        let factory = self
            .outputs
            .get(id)
            .ok_or_else(|| ObsError::UnknownOutput(id.to_string()))?;
        Ok(factory.create())
    }
}
