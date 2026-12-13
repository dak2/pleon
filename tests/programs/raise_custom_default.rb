class AppError < StandardError
  def initialize(msg = "app failed")
    super(msg)
  end
end

raise AppError
