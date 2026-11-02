class AppError < StandardError
  def initialize(msg = "app failed")
    super(msg)
  end
end

puts "start"
raise AppError, "explicit"
