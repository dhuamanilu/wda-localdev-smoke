# WDA LocalDev Smoke

Prototipo SwiftUI para comprobar, en un iPhone propio, si un runner WebDriverAgent firmado e instalado puede arrancar a través de LocalDevVPN con el cable desconectado. La prueba solo usa el estado HTTP de WDA. La app no incluye un runner ni un cliente de producción.

## Compilación

El workflow manual **iOS WDA Smoke IPA** usa un runner macOS de GitHub, compila el wrapper Rust de `idevice` y empaqueta `RadarWdaSmoke.ipa` con su checksum SHA-256. Para instalar el artefacto en el iPhone hace falta firmarlo y aprovisionarlo para el dispositivo. Para un [Personal Team](https://developer.apple.com/help/account/basics/about-your-developer-account), Apple indica que el perfil de aprovisionamiento vence en siete días.

## Prueba en un iPhone propio

1. Usa un iPhone en [Modo Desarrollador](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device) con WDA firmado e instalado y el Developer Disk Image compatible preparado para su versión de iOS. El prototipo usa el emparejamiento clásico que acepta `idevice::pairing_file::PairingFile`. El soporte de RPPairing, la preparación del DDI y la compatibilidad exacta dependen del dispositivo.
2. Instala la app ya firmada, desconecta USB y activa LocalDevVPN con dirección de dispositivo `10.7.0.1`. Conserva tu archivo de emparejamiento en el teléfono. La app lo copia al espacio privado, usa protección de archivo y excluye la copia del respaldo. El archivo acredita confianza con el iPhone y debe mantenerse privado.
3. Introduce el bundle ID exacto del runner instalado, pulsa **Arrancar WDA sin PC** y observa el diagnóstico de arranque. Pulsa **Comprobar WDA local** para verificar de forma independiente que `http://127.0.0.1:8100/status` devuelve HTTP 200 con `ready=true`. Pulsa **Detener WDA** al acabar.

La compilación confirma que se pudo producir el paquete. La ejecución sin USB, la disponibilidad de loopback y el comportamiento al pasar la app a segundo plano requieren probarse por separado en el dispositivo. El acceso a un coordinador HTTPS remoto tampoco forma parte de esta prueba.

## Diagnóstico de resolución del runner

El build 2 conserva el identificador de la app y emite mensajes `runner_lookup` en el panel de logs. El diagnóstico distingue un fallo de consulta, un `LookupResult` vacío, un resultado ausente o inválido, un ID que no aparece y los campos requeridos ausentes. Los campos se marcan como `missing` si faltan, están vacíos o tienen un tipo inesperado. Se conserva el código numérico de iOS cuando el servicio lo proporciona, junto con el tipo de error reconocido. El log omite las descripciones originales y los valores devueltos por la consulta.

El build 3 mantiene abierto el heartbeat del mismo proveedor TCP durante la prueba. `heartbeat active` confirma el primer intercambio Marco/Polo antes de abrir `installation_proxy`. `heartbeat alive` registra intercambios posteriores. `lookup_send` y `lookup_read` indican dónde falla el transporte y muestran el tipo de error de E/S y el código del sistema cuando está disponible.

## HTTPS desde datos móviles

`python tools/connectivity_probe.py` abre un puerto local durante diez minutos y muestra la ruta y un `probe_id` nuevo. La sonda sirve únicamente `GET /probe` y funciona por separado de los servicios de producción. Para la prueba externa, una entrada HTTPS con certificado válido debe dirigir esa ruta a este puerto local de DESKTOP.

En el iPhone, con Wi‑Fi apagado y LocalDevVPN activo, abre la ruta HTTPS en Safari. Espera HTTP 200 con `service=radar-iphone-probe` y el mismo `probe_id` que muestra DESKTOP. Eso verifica la ruta celular y TLS hasta la sonda de ese equipo. La autorización y el protocolo de trabajos requieren su propia prueba con trabajos simulados.

## Reparto previsto

DESKTOP conserva la cola, las reglas, las pausas y la autorización final. El iPhone inicia un lote manual, pide un trabajo cada vez, opera mediante su WDA local y guarda el resultado antes de reportarlo. El cliente necesita una identidad limitada al dispositivo y recibe únicamente los datos del trabajo concedido. Debe reutilizar el contrato de reservas y recibos del servidor e impedir un nuevo envío cuando el anterior quedó incierto.

## Simulación desde el iPhone

El build 4 añade **Simulación HTTPS**. `python tools/job_simulator.py --scenario receipt-reply-lost` inicia un simulador temporal en un puerto de loopback. Un túnel de prueba puede dirigir su URL al puerto que imprime el comando. La app acepta un origen temporal de `trycloudflare.com` y verifica que responda el protocolo ficticio. Los trabajos solo existen en memoria y la prueba no utiliza WDA ni credenciales.

El recorrido simulado reserva un trabajo, confirma la reserva, comprueba el permiso y reporta un recibo ficticio. El escenario `receipt-reply-lost` obliga a reenviar exactamente la misma solicitud de recibo una vez. `permit-denied` se detiene antes de reportar el recibo.

## Observación de WDA al cambiar de app

El build 5 da tres minutos de observación desde la primera respuesta de WDA, con un solo temporizador. Tras confirmar `ready=true`, mantén otra app en primer plano durante 45 segundos y vuelve al prototipo. Se registra el tiempo fuera y si sigue siendo el mismo proceso. Al volver, se comprueba automáticamente `GET /status` en loopback.

Los mensajes `xctest_start` y `xctest_end` incluyen tipo y códigos saneados. `wda_observation result=window_elapsed` identifica el fin de la ventana de prueba. Una respuesta satisfactoria al volver acredita disponibilidad en ese momento.
