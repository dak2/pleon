class FrozenConfig
  DEFAULTS = {
    sprite_limit: false,
    frames: 0,
    video_output: "video.EXT",
    stackprof_mode: nil,
  }.freeze

  def self.options(frames)
    DEFAULTS.merge({frames: frames})
  end
end

p FrozenConfig::DEFAULTS.frozen?
opt = FrozenConfig.options(30)
p opt
p opt.frozen?
opt[:sprite_limit] = true
p opt[:sprite_limit]

h = {a: 1}.freeze
begin
  h[:b] = 2
rescue FrozenError => e
  puts e.message
end
begin
  h[:a] += 1
rescue FrozenError => e
  puts e.message
end
begin
  h.delete(:a)
rescue FrozenError => e
  puts e.message
end
begin
  h[:c] ||= 3
rescue FrozenError => e
  puts e.message
end
p h
