use rusting_engine::prelude::*;
use rusting_engine::runtime::{
    Collider, ColliderShape, DirectionalLight, PhysicsBody, RigidBodyKind,
    SimulationClass,
};
fn create(s: &mut GameScene<'_>) {
    s.set_fullscreen(true);
    s.set_vsync(false);
    s.set_max_fps(None);
    s.set_render_scale(1.);
    {
        let mut settings = s
            .world()
            .resource_mut::<rusting_engine::runtime::RenderSettings>();
        settings.antialiasing = rusting_engine::runtime::Antialiasing::Off;
        settings.reflections = false;
        settings.background_color = [0., 0., 0., 1.];
    }
    s.set_window_title("Rusting Orbit");
    s.object("Game Camera")
        .set_position([0., 125., 200.])
        .look_at([0.; 3]);
    s.world().spawn((
        Transform {
            rotation: [-0.8, 0.5, 0.],
            ..Default::default()
        },
        DirectionalLight {
            illuminance: 60000.,
            shadows: false,
            ..Default::default()
        },
    ));
    let planet = s.spawn_sphere(
        "Planet",
        Transform {
            scale: [28.; 3],
            ..Transform::new([0.; 3])
        },
        &SphereSpawn::new().subdivisions(18),
    );
    let attach = |s: &mut GameScene<'_>,
                  e: bevy_ecs::entity::Entity,
                  body: RigidBody| {
        s.world().entity_mut(e).insert((
            PhysicsBody {
                simulation: SimulationClass::Gpu,
                solver: PhysicsSolver::Space,
                custom_shader: None,
            },
            body,
            Collider {
                shape: ColliderShape::Sphere { radius: 0.5 },
                friction: 0.12,
                restitution: 0.62,
                sensor: false,
            },
            rusting_engine::runtime::CollisionLayers::default(),
            rusting_engine::runtime::PhysicsSyncMode::default(),
        ));
    };
    attach(
        s,
        planet,
        RigidBody {
            kind: RigidBodyKind::Fixed,
            ..Default::default()
        },
    );
    let bytes = std::fs::read("../orbit.bin").unwrap();
    assert_eq!(bytes.len(), 240000);
    for (i, b) in bytes.chunks_exact(24).enumerate() {
        let [x, y, z, u, v, w] = std::array::from_fn(|j| {
            f32::from_le_bytes(b[4 * j..4 * j + 4].try_into().unwrap())
        });
        let e = s.spawn_cube(
            format!("Cube{i}"),
            Transform::new([x, y, z]),
            &CubeSpawn::new(),
        );
        attach(
            s,
            e,
            RigidBody {
                linear_velocity: [u, v, w],
                gravity_scale: 44.,
                ..Default::default()
            },
        );
    }
}
fn update(s: &mut GameScene<'_>, _: &FrameTime) {
    s.once("orbit", create);
}
rusting_game!("testGame/scenes/main.rscene", update);
