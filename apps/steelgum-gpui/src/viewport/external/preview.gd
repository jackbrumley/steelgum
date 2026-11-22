extends SceneTree

var camera: Camera3D
var pivot: Vector3
var drag := 0

func _initialize() -> void:
	call_deferred("_load_snapshot")

func _load_snapshot() -> void:
	var scene: Variant = JSON.parse_string(FileAccess.get_file_as_string("res://scene.json"))
	if not scene is Dictionary:
		push_error("Steelgum scene snapshot could not be loaded")
		quit(1)
		return
	for object in scene.objects:
		var node := MeshInstance3D.new()
		var mesh := BoxMesh.new()
		mesh.size = _vec(object.size)
		var material := StandardMaterial3D.new()
		material.albedo_color = _color(object.color)
		if scene.flat:
			material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mesh.material = material
		node.mesh = mesh
		node.position = _vec(object.center)
		root.add_child(node)
	var lighting: Dictionary = scene.lighting
	var world := WorldEnvironment.new()
	world.environment = Environment.new()
	world.environment.background_mode = Environment.BG_COLOR
	world.environment.background_color = _color(lighting.background)
	world.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	world.environment.ambient_light_color = Color.WHITE
	world.environment.ambient_light_energy = clampf(lighting.ambient_brightness / 340.0, 0.0, 8.0)
	root.add_child(world)
	var sun := DirectionalLight3D.new()
	sun.light_color = _color(lighting.get("sun_color", [255, 255, 255]))
	sun.light_energy = lighting.sun_illuminance / 7000.0
	sun.shadow_enabled = lighting.sun_shadows and not scene.flat
	root.add_child(sun)
	sun.look_at(-_vec(lighting.sun_from))
	camera = Camera3D.new()
	camera.near = maxf(scene.near, 0.001)
	camera.far = scene.far
	if scene.orthographic_height != null:
		camera.projection = Camera3D.PROJECTION_ORTHOGONAL
		camera.size = scene.orthographic_height
	else:
		camera.fov = rad_to_deg(scene.vertical_fov)
	root.add_child(camera)
	camera.position = _vec(scene.position)
	var q: Array = scene.orientation
	camera.quaternion = Quaternion(q[0], q[1], q[2], q[3])
	pivot = _vec(scene.pivot)
	camera.make_current()
	var input := PreviewInput.new()
	input.preview = self
	root.add_child(input)

func _vec(data: Array) -> Vector3:
	return Vector3(data[0], data[1], data[2])

func _color(data: Array) -> Color:
	return Color8(data[0], data[1], data[2])

func _process(delta: float) -> bool:
	if not is_instance_valid(camera):
		return false
	var move := Vector3.ZERO
	move.x = float(Input.is_physical_key_pressed(KEY_D)) - float(Input.is_physical_key_pressed(KEY_A))
	move.z = float(Input.is_physical_key_pressed(KEY_S)) - float(Input.is_physical_key_pressed(KEY_W))
	move.y = float(Input.is_physical_key_pressed(KEY_SPACE)) - float(Input.is_physical_key_pressed(KEY_CTRL))
	var boost := 4.0 if Input.is_physical_key_pressed(KEY_SHIFT) else 1.0
	var motion := camera.basis * move.normalized() * (18.0 * delta * boost)
	camera.position += motion
	pivot += motion
	return false

func handle_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		if event.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_MIDDLE]:
			drag = event.button_index if event.pressed else 0
		elif event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var amount := 1.0 if event.button_index == MOUSE_BUTTON_WHEEL_UP else -1.0
			if camera.projection == Camera3D.PROJECTION_ORTHOGONAL:
				camera.size *= pow(1.12, -amount)
			else:
				camera.position -= camera.basis.z * amount * 2.0
	elif event is InputEventMouseMotion and drag != 0:
		var relative := (event as InputEventMouseMotion).relative
		if drag == MOUSE_BUTTON_MIDDLE:
			var motion := (-camera.basis.x * relative.x + camera.basis.y * relative.y) * 0.03
			camera.position += motion
			pivot += motion
		elif camera.projection == Camera3D.PROJECTION_PERSPECTIVE:
			var offset := camera.position - pivot
			camera.rotate_y(-relative.x * 0.005)
			camera.rotate_object_local(Vector3.RIGHT, -relative.y * 0.005)
			if event.alt_pressed:
				camera.position = pivot + camera.basis.z * offset.length()
			else:
				pivot = camera.position - camera.basis.z * offset.length()

class PreviewInput extends Node:
	var preview: Variant
	func _unhandled_input(event: InputEvent) -> void:
		preview.handle_input(event)
