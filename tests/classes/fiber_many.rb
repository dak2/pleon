kept = []
40000.times do |i|
  f = Fiber.new { i } #: Fiber[fb_value]
  f.resume
  kept << f
end
p kept.size
