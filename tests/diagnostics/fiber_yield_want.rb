g = Fiber.new do
  z = Fiber.yield("str") #: Fiber[Integer | String]?
  z ? 1 : 2
end #: Fiber[Integer]
