use super::WidgetHostNative;
use op_editor_core::model3d::{Control3d, Model3d, Solid};
use op_editor_ui::widgets::{PropertyPanelAction, ToolbarAction};

#[test]
fn model3d_toolbar_inspector_and_pointer_orbit() {
    let mut host = WidgetHostNative::new();
    let (w, h) = (1440., 900.);
    host.last_viewport_w = w;
    host.last_viewport_h = h;
    assert!(host.dispatch_toolbar_action(ToolbarAction::Create3d));
    let id = host.editor_state().selection.anchor.clone();
    let scene = host
        .layout_scene()
        .active_page()
        .unwrap()
        .find(id.as_str())
        .unwrap();
    assert_eq!(scene.widget.as_ref().unwrap().kind, "model3d");
    let b = scene.bounds;
    let (ox, oy, _, _) = host.canvas_region(w, h);
    let (x, y) = (
        ox + b.origin.x + b.size.x * 0.5,
        oy + b.origin.y + b.size.y * 0.5,
    );
    let old = host.editor_state().history.past.len();
    host.apply_property_action(PropertyPanelAction::Model3d(Control3d::Kind(
        Solid::Cylinder,
    )));
    assert_eq!(
        Model3d::read(host.editor_state().selected_node().unwrap())
            .unwrap()
            .parts[0]
            .kind,
        Solid::Cylinder
    );
    assert_eq!(host.editor_state().history.past.len(), old + 1);
    host.set_now_ms(1000);
    host.apply_press(x, y, w, h);
    host.apply_release_with_viewport(w, h);
    host.set_now_ms(1130);
    host.apply_press(x, y, w, h);
    assert!(host.editor_state().editor_ui.model_orbit.is_some());
    host.apply_cursor_move(x + 20., y + 16.);
    host.apply_release_with_viewport(w, h);
    let final_spec = Model3d::read(host.editor_state().selected_node().unwrap()).unwrap();
    assert_eq!(final_spec.yaw, 20.);
    assert_eq!(final_spec.pitch, 30.);
    assert!(host.editor_state().editor_ui.model_orbit.is_none());
}

#[test]
fn model3d_real_control_hits_create_a_scene_and_add_a_part() {
    use op_editor_ui::{
        widgets::{host_canvas_geometry::toolbar_rect_for, PropertyPanel, Toolbar, ToolbarHit},
        Point2D,
    };
    let mut host = WidgetHostNative::new();
    let (w, h) = (1440., 960.);
    let toolbar = Toolbar::for_editor(host.editor_state());
    let rect = toolbar_rect_for(host.editor_state());
    let x = rect.origin.x + rect.size.x * 0.5;
    let y = (0..rect.size.y as i32)
        .map(|dy| rect.origin.y + dy as f32)
        .find(|&y| {
            toolbar.hit_test(rect, Point2D::new(x, y))
                == Some(ToolbarHit::Action(ToolbarAction::Create3d))
        })
        .unwrap();
    host.apply_press(x, y + 9., w, h);
    host.apply_release_with_viewport(w, h);
    assert_eq!(
        host.editor_state().selected_node().and_then(Model3d::read),
        Some(Model3d::default())
    );
    let panel = PropertyPanel::for_selection(host.editor_state()).unwrap();
    let rail = host.property_rect(w, h);
    let point = (0..(h / 5.) as i32)
        .flat_map(|row| {
            (0..(rail.size.x / 7.) as i32).map(move |col| {
                Point2D::new(
                    rail.origin.x + col as f32 * 7.,
                    rail.origin.y + row as f32 * 5.,
                )
            })
        })
        .find(|&p| {
            panel.hit_test_action(rail, p) == Some(PropertyPanelAction::Model3d(Control3d::Add))
        })
        .unwrap();
    host.apply_press(point.x, point.y, w, h);
    host.apply_release_with_viewport(w, h);
    assert_eq!(
        host.editor_state()
            .selected_node()
            .and_then(Model3d::read)
            .unwrap()
            .parts
            .len(),
        2
    );
    if let Some(out) = std::env::var_os("OP_3D_CAPTURE") {
        let mut gpu = crate::WgpuDesktopRenderer::new_headless(w as u32, h as u32, 1.).unwrap();
        let pixels = gpu.paint_host_to_rgba8(&mut host).unwrap();
        std::fs::write(out, pixels).unwrap();
    }
}

#[test]
fn model3d_stage_group_part_visibility_lock_and_export_action() {
    use op_editor_core::model3d::Part;
    use op_editor_ui::widgets::{press_flow, LayerPanel, LayerPanelHit};
    let mut host = WidgetHostNative::new();
    let mut spec = Model3d::default();
    let mut roof = Part::new("飞檐".into(), Solid::Cone);
    roof.group = "塔身".into();
    spec.parts.push(roof);
    let state = host.editor_state_mut();
    let root = state.create_model_3d(spec, (300., 300.)).unwrap();
    let panel = LayerPanel::from_editor(state);
    let id = panel
        .items
        .iter()
        .find(|item| item.label == "飞檐")
        .unwrap()
        .node_id
        .clone();
    let group = panel
        .items
        .iter()
        .find(|item| item.label == "塔身")
        .unwrap()
        .node_id
        .clone();
    press_flow::apply_layer_panel_click(state, LayerPanelHit::Layer(id.clone()), 300, false);
    assert_eq!(state.selection.anchor, root);
    assert_eq!(state.stage_spec().unwrap().active, 1);
    assert!(LayerPanel::from_editor(state).is_row_selected(&id));
    press_flow::apply_layer_panel_click(state, LayerPanelHit::ToggleLocked(id), 500, false);
    assert!(!state.change_selected_model_3d(Control3d::Move(0, 1)));
    press_flow::apply_layer_panel_click(
        state,
        LayerPanelHit::ToggleHidden(group.clone()),
        600,
        false,
    );
    assert!(state.stage_spec().unwrap().parts[1].hidden);
    press_flow::apply_layer_panel_click(state, LayerPanelHit::ToggleCollapsed(group), 800, false);
    assert!(!LayerPanel::from_editor(state)
        .items
        .iter()
        .any(|item| item.label == "飞檐"));
    let past = state.history.past.len();
    host.apply_property_action(PropertyPanelAction::ExportGlb);
    assert_eq!(
        host.editor_state().editor_ui.pending_file_action,
        Some(op_editor_core::FileAction::ExportGlb)
    );
    assert_eq!(host.editor_state().history.past.len(), past);
}

#[test]
fn model3d_draw_optional_stage_fixture() {
    let (Some(file), Some(out)) = (
        std::env::var_os("OP_STAGE_FIXTURE"),
        std::env::var_os("OP_STAGE_CAPTURE"),
    ) else {
        return;
    };
    let s = std::fs::read_to_string(file).unwrap();
    let d = jian_ops_schema::load_str(&s).unwrap().value;
    let mut host = WidgetHostNative::new();
    host.install_open_document(d, None, Some("锁妖塔.op".into()))
        .unwrap();
    let state = host.editor_state_mut();
    let id = op_editor_core::NodeId::new("n1");
    state.set_single_selection(id);
    assert!(state.stage_spec().is_some());
    let mut gpu = crate::WgpuDesktopRenderer::new_headless(1600, 1080, 1.).unwrap();
    let pixels = gpu.paint_host_to_rgba8(&mut host).unwrap();
    std::fs::write(out, pixels).unwrap();
}
