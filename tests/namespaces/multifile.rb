require_relative "require/shared_lib"
require_relative "require/shared_more"

module Shared
  class Writer
    def width = Reader.new.width + 1
  end
end

puts Shared::Writer.new.width
puts Shared.one
puts Shared::More.new.width
