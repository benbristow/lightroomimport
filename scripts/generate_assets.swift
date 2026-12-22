import AppKit
import CoreGraphics
import Foundation

// Renders a 1024x1024 macOS-style app icon and a 660x420 DMG installer background.

func savePNG(_ image: NSImage, to path: String) {
    guard let tiff = image.tiffRepresentation,
          let rep = NSBitmapImageRep(data: tiff),
          let png = rep.representation(using: .png, properties: [:]) else {
        fatalError("Failed to encode PNG for \(path)")
    }
    try! png.write(to: URL(fileURLWithPath: path))
}

func makeIcon(size: CGFloat) -> NSImage {
    let img = NSImage(size: NSSize(width: size, height: size))
    img.lockFocus()
    guard let ctx = NSGraphicsContext.current?.cgContext else {
        fatalError("No graphics context")
    }

    // Outer macOS icon padding
    let inset = size * 0.085
    let cardRect = CGRect(x: inset, y: inset, width: size - inset * 2, height: size - inset * 2)
    let corner = size * 0.205
    let squircle = CGPath(roundedRect: cardRect, cornerWidth: corner, cornerHeight: corner, transform: nil)

    // Subtle drop shadow
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -size * 0.022), blur: size * 0.045, color: NSColor.black.withAlphaComponent(0.45).cgColor)
    ctx.addPath(squircle)
    ctx.setFillColor(NSColor(calibratedRed: 0.09, green: 0.10, blue: 0.12, alpha: 1.0).cgColor)
    ctx.fillPath()
    ctx.restoreGState()

    // Background gradient
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.clip()
    let bgColors = [
        NSColor(calibratedRed: 0.17, green: 0.18, blue: 0.22, alpha: 1.0).cgColor,
        NSColor(calibratedRed: 0.08, green: 0.09, blue: 0.11, alpha: 1.0).cgColor,
    ] as CFArray
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let grad = CGGradient(colorsSpace: colorSpace, colors: bgColors, locations: [0.0, 1.0])!
    ctx.drawLinearGradient(grad, start: CGPoint(x: size * 0.5, y: size), end: CGPoint(x: size * 0.5, y: 0), options: [])

    // Subtle warm radial glow behind the arrow
    let glowColors = [
        NSColor(calibratedRed: 0.94, green: 0.63, blue: 0.24, alpha: 0.28).cgColor,
        NSColor(calibratedRed: 0.94, green: 0.63, blue: 0.24, alpha: 0.0).cgColor,
    ] as CFArray
    let glow = CGGradient(colorsSpace: colorSpace, colors: glowColors, locations: [0.0, 1.0])!
    ctx.drawRadialGradient(
        glow,
        startCenter: CGPoint(x: size * 0.5, y: size * 0.52),
        startRadius: 0,
        endCenter: CGPoint(x: size * 0.5, y: size * 0.52),
        endRadius: size * 0.42,
        options: []
    )
    ctx.restoreGState()

    // Inner rim highlight
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.setStrokeColor(NSColor(calibratedRed: 1.0, green: 0.78, blue: 0.45, alpha: 0.30).cgColor)
    ctx.setLineWidth(size * 0.008)
    ctx.strokePath()
    ctx.restoreGState()

    // Stylized SD card silhouette (top-left chamfered corner)
    let sdW = size * 0.46
    let sdH = size * 0.56
    let sdX = (size - sdW) * 0.5
    let sdY = size * 0.23
    let cut = size * 0.09
    let sdR = size * 0.032

    let sdPath = CGMutablePath()
    sdPath.move(to: CGPoint(x: sdX + sdR, y: sdY))
    sdPath.addLine(to: CGPoint(x: sdX + sdW - sdR, y: sdY))
    sdPath.addQuadCurve(to: CGPoint(x: sdX + sdW, y: sdY + sdR), control: CGPoint(x: sdX + sdW, y: sdY))
    sdPath.addLine(to: CGPoint(x: sdX + sdW, y: sdY + sdH - sdR))
    sdPath.addQuadCurve(to: CGPoint(x: sdX + sdW - sdR, y: sdY + sdH), control: CGPoint(x: sdX + sdW, y: sdY + sdH))
    sdPath.addLine(to: CGPoint(x: sdX + cut, y: sdY + sdH))
    sdPath.addLine(to: CGPoint(x: sdX, y: sdY + sdH - cut))
    sdPath.addLine(to: CGPoint(x: sdX, y: sdY + sdR))
    sdPath.addQuadCurve(to: CGPoint(x: sdX + sdR, y: sdY), control: CGPoint(x: sdX, y: sdY))
    sdPath.closeSubpath()

    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -size * 0.012), blur: size * 0.025, color: NSColor.black.withAlphaComponent(0.35).cgColor)
    ctx.addPath(sdPath)
    ctx.setFillColor(NSColor(calibratedRed: 0.14, green: 0.15, blue: 0.19, alpha: 1.0).cgColor)
    ctx.fillPath()
    ctx.restoreGState()

    ctx.addPath(sdPath)
    ctx.setStrokeColor(NSColor(calibratedRed: 0.91, green: 0.63, blue: 0.24, alpha: 0.92).cgColor)
    ctx.setLineWidth(size * 0.020)
    ctx.strokePath()

    // Gold SD card contact pins along the top
    ctx.setFillColor(NSColor(calibratedRed: 0.94, green: 0.72, blue: 0.34, alpha: 0.85).cgColor)
    let pinCount = 5
    let pinW = size * 0.032
    let pinH = size * 0.068
    let pinGap = size * 0.022
    let totalPinsW = CGFloat(pinCount) * pinW + CGFloat(pinCount - 1) * pinGap
    let pinsStartX = sdX + sdW - totalPinsW - size * 0.055
    let pinY = sdY + sdH - pinH - size * 0.042
    for i in 0..<pinCount {
        let px = pinsStartX + CGFloat(i) * (pinW + pinGap)
        let pr = CGRect(x: px, y: pinY, width: pinW, height: pinH)
        let pp = CGPath(roundedRect: pr, cornerWidth: size * 0.008, cornerHeight: size * 0.008, transform: nil)
        ctx.addPath(pp)
        ctx.fillPath()
    }

    // Bold amber camera/import arrow inside the SD card
    let cx = size * 0.5
    let arrowTop = sdY + sdH * 0.62
    let arrowMid = sdY + sdH * 0.28
    let arrowBot = sdY + sdH * 0.14
    let headHalfW = size * 0.135
    let shaftW = size * 0.062

    let arrowPath = CGMutablePath()
    arrowPath.move(to: CGPoint(x: cx - shaftW * 0.5, y: arrowTop))
    arrowPath.addLine(to: CGPoint(x: cx + shaftW * 0.5, y: arrowTop))
    arrowPath.addLine(to: CGPoint(x: cx + shaftW * 0.5, y: arrowMid))
    arrowPath.addLine(to: CGPoint(x: cx + headHalfW, y: arrowMid))
    arrowPath.addLine(to: CGPoint(x: cx, y: arrowBot))
    arrowPath.addLine(to: CGPoint(x: cx - headHalfW, y: arrowMid))
    arrowPath.addLine(to: CGPoint(x: cx - shaftW * 0.5, y: arrowMid))
    arrowPath.closeSubpath()

    ctx.saveGState()
    ctx.addPath(arrowPath)
    ctx.clip()
    let amberColors = [
        NSColor(calibratedRed: 0.99, green: 0.78, blue: 0.36, alpha: 1.0).cgColor,
        NSColor(calibratedRed: 0.87, green: 0.52, blue: 0.16, alpha: 1.0).cgColor,
    ] as CFArray
    let amberGrad = CGGradient(colorsSpace: colorSpace, colors: amberColors, locations: [0.0, 1.0])!
    ctx.drawLinearGradient(amberGrad, start: CGPoint(x: cx, y: arrowTop), end: CGPoint(x: cx, y: arrowBot), options: [])
    ctx.restoreGState()

    // Small "RAW" pill badge at bottom-right corner of the squircle
    let pillW = size * 0.26
    let pillH = size * 0.105
    let pillRect = CGRect(x: cardRect.maxX - pillW - size * 0.055, y: cardRect.minY + size * 0.055, width: pillW, height: pillH)
    let pillPath = CGPath(roundedRect: pillRect, cornerWidth: pillH * 0.32, cornerHeight: pillH * 0.32, transform: nil)
    ctx.addPath(pillPath)
    ctx.setFillColor(NSColor(calibratedRed: 0.91, green: 0.63, blue: 0.24, alpha: 1.0).cgColor)
    ctx.fillPath()

    let para = NSMutableParagraphStyle()
    para.alignment = .center
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: size * 0.058, weight: .heavy),
        .foregroundColor: NSColor(calibratedRed: 0.09, green: 0.10, blue: 0.12, alpha: 1.0),
        .paragraphStyle: para,
    ]
    let text = "RAW" as NSString
    let tSize = text.size(withAttributes: attrs)
    text.draw(in: CGRect(x: pillRect.minX, y: pillRect.midY - tSize.height * 0.5 - size * 0.003, width: pillRect.width, height: tSize.height), withAttributes: attrs)

    img.unlockFocus()
    return img
}

func makeDmgBackground(width: CGFloat, height: CGFloat) -> NSImage {
    let img = NSImage(size: NSSize(width: width, height: height))
    img.lockFocus()
    guard let ctx = NSGraphicsContext.current?.cgContext else {
        fatalError("No graphics context")
    }

    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bgColors = [
        NSColor(calibratedRed: 0.14, green: 0.15, blue: 0.18, alpha: 1.0).cgColor,
        NSColor(calibratedRed: 0.09, green: 0.10, blue: 0.12, alpha: 1.0).cgColor,
    ] as CFArray
    let grad = CGGradient(colorsSpace: colorSpace, colors: bgColors, locations: [0.0, 1.0])!
    ctx.drawLinearGradient(grad, start: CGPoint(x: width * 0.5, y: height), end: CGPoint(x: width * 0.5, y: 0), options: [])

    // Title text at top
    let para = NSMutableParagraphStyle()
    para.alignment = .center
    let titleAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 22, weight: .semibold),
        .foregroundColor: NSColor(calibratedWhite: 0.94, alpha: 1.0),
        .paragraphStyle: para,
    ]
    let title = "Lightroom Import" as NSString
    title.draw(in: CGRect(x: 0, y: height - 58, width: width, height: 32), withAttributes: titleAttrs)

    let subAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 13, weight: .regular),
        .foregroundColor: NSColor(calibratedWhite: 0.65, alpha: 1.0),
        .paragraphStyle: para,
    ]
    let sub = "Drag Lightroom Import into Applications to install" as NSString
    sub.draw(in: CGRect(x: 0, y: height - 82, width: width, height: 22), withAttributes: subAttrs)

    // Amber drag arrow between left icon (175) and right Applications icon (485)
    let arrowY = height * 0.48
    let startX: CGFloat = 265
    let endX: CGFloat = 395

    ctx.setStrokeColor(NSColor(calibratedRed: 0.91, green: 0.63, blue: 0.24, alpha: 0.85).cgColor)
    ctx.setLineWidth(5)
    ctx.setLineCap(.round)
    ctx.move(to: CGPoint(x: startX, y: arrowY))
    ctx.addLine(to: CGPoint(x: endX - 10, y: arrowY))
    ctx.strokePath()

    ctx.move(to: CGPoint(x: endX - 24, y: arrowY + 14))
    ctx.addLine(to: CGPoint(x: endX - 4, y: arrowY))
    ctx.addLine(to: CGPoint(x: endX - 24, y: arrowY - 14))
    ctx.strokePath()

    // Footer attribution
    let footAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 11, weight: .medium),
        .foregroundColor: NSColor(calibratedRed: 0.91, green: 0.63, blue: 0.24, alpha: 0.78),
        .paragraphStyle: para,
    ]
    let foot = "Ben Bristow · ben.bristow.me" as NSString
    foot.draw(in: CGRect(x: 0, y: 22, width: width, height: 18), withAttributes: footAttrs)

    img.unlockFocus()
    return img
}

let args = CommandLine.arguments
let outDir = args.count > 1 ? args[1] : "assets"
try FileManager.default.createDirectory(atPath: outDir, withIntermediateDirectories: true)

let icon = makeIcon(size: 1024)
savePNG(icon, to: "\(outDir)/AppIcon_1024.png")

let bg = makeDmgBackground(width: 660, height: 420)
savePNG(bg, to: "\(outDir)/dmg_background.png")
print("Generated \(outDir)/AppIcon_1024.png and \(outDir)/dmg_background.png")
