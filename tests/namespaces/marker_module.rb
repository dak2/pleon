module Tagged
end

module Limits
  MAX = 3
end

class Widget
  include Tagged
  include Limits

  def size = 2
end

puts Widget.new.size
