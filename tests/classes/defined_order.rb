p defined?(DefOrdLater)
p defined?(DefOrdLater::LIM)
p defined?(DefOrdTop)
p defined?(::DefOrdTop)
p defined?(::String)
p defined?(Object)
p defined?(Math)
p defined?(Math::PI)
p defined?(::Math::E)
p defined?(Process::CLOCK_MONOTONIC)

class DefOrdLater
  LIM = 3

  def self_check
    [defined?(DefOrdLater), defined?(LIM), defined?(DefOrdLater::LIM), defined?(DefOrdAfter)]
  end

  p defined?(LIM)
  p defined?(DefOrdLater)
  p defined?(DefOrdLater::LIM)
end

DefOrdTop = 5
p defined?(DefOrdTop)
p defined?(::DefOrdTop)
p defined?(DefOrdLater)
p defined?(DefOrdLater::LIM)
p defined?(DefOrdTop::Inner)

class DefOrdAfter
  def go
    [defined?(DefOrdLater::LIM), defined?(DefOrdLater), defined?(DefOrdNever)]
  end
end

p DefOrdLater.new.self_check
p DefOrdAfter.new.go

DefOrdLambda = 1
p defined?(DefOrdLambda)
