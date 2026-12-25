//! Which systems of a schedule the scheduler may run in either order.

use alloc::sync::Arc;
use std::sync::{Mutex, PoisonError};

use bevy_ecs::{
    component::ComponentId,
    query::FilteredAccess,
    schedule::{
        graph::DiGraph, FlattenedDependencies, NodeId, ScheduleBuildError, ScheduleBuildPass,
        ScheduleGraph, ScheduleLabel, SystemKey, SystemSetKey,
    },
    system::{System, SystemAccess},
    world::World,
};
use bevy_platform::hash::FixedHasher;
use indexmap::IndexSet;

/// A system of a schedule, as far as its order against others depends on it.
#[derive(Clone, Debug)]
pub struct OrderedSystem {
    /// The system's name with its module path.
    pub name: String,
    /// The system's name without the path, which stays when upstream moves the system.
    pub short_name: String,
    /// Whether the system has a buffer that is applied after it ran, as every
    /// system with `Commands` or a `RenderContext` has.
    pub has_deferred: bool,
    access: SystemAccess,
}

impl OrderedSystem {
    /// Whether the system may read the component, by its name or because it
    /// may read everything.
    pub fn reads(&self, component: ComponentId) -> bool {
        match &self.access {
            SystemAccess::None => false,
            SystemAccess::Exclusive => true,
            SystemAccess::Shared(access) => access.combined_access().has_read(component),
        }
    }

    /// Whether one of the system's parameters asks for the component itself.
    /// A system that only takes the whole world doesn't.
    pub fn reads_by_name(&self, component: ComponentId) -> bool {
        let SystemAccess::Shared(access) = &self.access else {
            return false;
        };
        access
            .filtered_accesses()
            .iter()
            .map(FilteredAccess::access)
            .any(|access| access.has_read(component) && !access.has_read_all())
    }
}

/// The systems of a schedule and the pairs among them that have no order.
#[derive(Clone, Debug)]
pub struct ScheduleOrder {
    systems: Vec<OrderedSystem>,
    unordered: Vec<(usize, usize)>,
    /// The places of all `systems`, in one order in which they may run.
    sorted: Vec<usize>,
}

impl ScheduleOrder {
    /// Builds the schedule and reads the order from the scheduler's own graph,
    /// after system sets are resolved into their systems.
    ///
    /// An order that only a weak chain of sets gives counts as an order here.
    /// The scheduler keeps it if the earlier system has a deferred buffer or the
    /// two systems conflict, and drops it otherwise. So for systems that
    /// [have a buffer](OrderedSystem::has_deferred) the answer is exact.
    ///
    /// # Panics
    ///
    /// If the schedule can't be built, or was built before: the scheduler shows
    /// its graph only while it builds.
    pub fn of(world: &mut World, label: impl ScheduleLabel) -> Self {
        let label = label.intern();
        let captured = Captured::default();
        world.schedule_scope(label, |world, schedule| {
            schedule.add_build_pass(CaptureOrder(captured.clone()));
            let built = schedule.initialize(world);
            schedule.remove_build_pass::<CaptureOrder>();
            if let Err(error) = built {
                panic!(
                    "{label:?} can't be built: {}",
                    error.to_string(schedule.graph(), world)
                );
            }
        });
        let order = captured
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        order.unwrap_or_else(|| panic!("{label:?} was built before its order was asked for"))
    }

    /// The systems that may read the component.
    pub fn readers(&self, component: ComponentId) -> impl Iterator<Item = &OrderedSystem> {
        self.systems
            .iter()
            .filter(move |system| system.reads(component))
    }

    /// The systems that may read the component, in one order in which the
    /// scheduler may run them. Two of them that have an order between them
    /// are in that order here. Two that have none may be either way round.
    pub fn readers_in_order(&self, component: ComponentId) -> Vec<&OrderedSystem> {
        self.sorted
            .iter()
            .map(|&place| &self.systems[place])
            .filter(|system| system.reads(component))
            .collect()
    }

    /// The pairs of systems that may both read the component and that may run
    /// in either order, each pair and the whole list sorted by name.
    pub fn unordered_readers(
        &self,
        component: ComponentId,
    ) -> Vec<(&OrderedSystem, &OrderedSystem)> {
        let mut pairs: Vec<_> = self
            .unordered
            .iter()
            .map(|&(first, second)| (&self.systems[first], &self.systems[second]))
            .filter(|(first, second)| first.reads(component) && second.reads(component))
            .map(|(first, second)| {
                if first.name <= second.name {
                    (first, second)
                } else {
                    (second, first)
                }
            })
            .collect();
        pairs.sort_by(|a, b| (&a.0.name, &a.1.name).cmp(&(&b.0.name, &b.1.name)));
        pairs
    }
}

type Captured = Arc<Mutex<Option<ScheduleOrder>>>;

/// A step of the schedule build that changes nothing and copies what it sees.
#[derive(Debug)]
struct CaptureOrder(Captured);

impl ScheduleBuildPass for CaptureOrder {
    fn add_dependency(&mut self, _: NodeId, _: NodeId, _: bool, _: bool) {}

    fn collapse_set(
        &mut self,
        _: SystemSetKey,
        _: &IndexSet<SystemKey, FixedHasher>,
        _: &DiGraph<NodeId>,
    ) -> impl Iterator<Item = (NodeId, NodeId)> {
        core::iter::empty()
    }

    fn build(
        &mut self,
        _: &mut World,
        graph: &mut ScheduleGraph,
        mut dependencies: FlattenedDependencies<'_>,
    ) -> Result<(), ScheduleBuildError> {
        let analysis = dependencies
            .analyze()
            .map_err(ScheduleBuildError::FlatDependencySort)?;
        let keys: Vec<SystemKey> = graph.systems.iter().map(|(key, ..)| key).collect();
        let index_of = |key: &SystemKey| keys.iter().position(|other| other == key);
        let unordered = analysis
            .disconnected()
            .iter()
            .filter_map(|(first, second)| Some((index_of(first)?, index_of(second)?)))
            .collect();
        let sorted: Vec<usize> = dependencies
            .get_toposort()
            .expect("the analysis has sorted the graph")
            .iter()
            .filter_map(index_of)
            .collect();
        assert_eq!(
            sorted.len(),
            keys.len(),
            "the scheduler's graph holds every system once"
        );
        let systems = keys.iter().map(|&key| ordered_system(graph, key)).collect();
        let order = ScheduleOrder {
            systems,
            unordered,
            sorted,
        };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(order);
        Ok(())
    }
}

fn ordered_system(graph: &ScheduleGraph, key: SystemKey) -> OrderedSystem {
    let system = &graph.systems[key];
    let name = system.name();
    OrderedSystem {
        name: name.to_string(),
        short_name: name.shortname().to_string(),
        has_deferred: system.has_deferred(),
        access: system.access().clone(),
    }
}
