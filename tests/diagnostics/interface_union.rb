class Meter
  def level = 2
end

class Probe
  def level = 0
end

def meter_total(m)
  m.level
end

puts meter_total(Meter.new)
puts meter_total(Probe.new)
