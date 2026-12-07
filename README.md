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
