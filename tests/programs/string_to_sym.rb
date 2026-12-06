opts = { frames: 0, print_fps: 1 }
names = ["frames", "print-fps", "other", "other"]
seen = {}
names.each do |a|
  key = a.tr("-", "_").to_sym
  p key
  p opts.key?(key)
  p key == :frames
  seen[key] = a
end
p seen.size
p "intern".intern
